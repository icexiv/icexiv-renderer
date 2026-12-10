//! Audit the DB's default previews against the renderer's native CPU assembly path.
mod input;
mod recipe;
mod vfs;

use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use input::{Inputs, id};
use recipe::Worker;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use vfs::Vfs;

#[derive(Parser)]
#[command(about = "Audit default DB item previews using native CPU loaders")]
struct Options {
    #[arg(long, default_value = "../icexiv-db")]
    db: PathBuf,
    #[arg(long, default_value = "target/item-assembly.jsonl")]
    out: PathBuf,
    #[arg(long, value_delimiter = ',')]
    items: Vec<u32>,
    #[arg(long, default_value_t = 0)]
    min_id: u32,
    #[arg(long, default_value_t = u32::MAX)]
    max_id: u32,
    #[arg(long, default_value_t = 1)]
    jobs: usize,
    #[arg(long)]
    shards: Option<usize>,
    /// Run just one shard (zero-based index/count).
    #[arg(long)]
    shard: Option<String>,
    #[arg(long)]
    interleave: bool,
    #[arg(long)]
    resume_dir: Option<PathBuf>,
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

fn lock(path: &Path) -> Result<File> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(suffix(path, ".lock"))?;
    lock.try_lock()
        .with_context(|| format!("another audit is writing {}", path.display()))?;
    Ok(lock)
}

fn previous(path: &Path, header: &Value, items: &[&Value], finished: bool) -> Result<usize> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut bytes = Vec::new();
    let mut valid_bytes = 0;
    let mut lines = 0;
    loop {
        bytes.clear();
        if reader.read_until(b'\n', &mut bytes)? == 0 {
            break;
        }
        if !bytes.ends_with(b"\n") {
            ensure!(!finished, "incomplete finished shard");
            OpenOptions::new()
                .write(true)
                .open(path)?
                .set_len(valid_bytes)?;
            break;
        }
        valid_bytes += bytes.len() as u64;
        let row: Value = serde_json::from_slice(&bytes)?;
        if lines == 0 {
            ensure!(
                &row == header,
                "cannot resume {}: inputs or selection changed",
                path.display()
            );
        } else {
            ensure!(
                Some(id(&row)?) == items.get(lines - 1).map(|r| id(r)).transpose()?,
                "unexpected item at line {}",
                lines + 1
            );
        }
        lines += 1;
    }
    ensure!(
        !finished || lines == items.len() + 1,
        "incomplete finished shard"
    );
    Ok(lines)
}

fn source_header<'a>(input: &Inputs, items: impl Iterator<Item = &'a Value>) -> Result<Value> {
    let ids = items.map(id).collect::<Result<Vec<_>>>()?;
    let mut source = input.source.clone();
    source["items"] = json!(ids.len());
    source["selectedIdsSha256"] = json!(sha256(&serde_json::to_vec(&ids)?));
    Ok(json!({ "source": source }))
}

fn run_shard(
    input: &Inputs,
    worker: &Worker,
    path: &Path,
    items: Vec<&Value>,
    resume: bool,
) -> Result<()> {
    let _lock = lock(path)?;
    let temp = suffix(path, ".tmp");
    let header = source_header(input, items.iter().copied())?;
    if resume && path.exists() {
        previous(path, &header, &items, true)?;
        return Ok(());
    }
    let lines = if resume && temp.exists() {
        previous(&temp, &header, &items, false)?
    } else {
        0
    };
    let mut writer = BufWriter::new(
        OpenOptions::new()
            .create(true)
            .write(true)
            .append(lines > 0)
            .truncate(lines == 0)
            .open(&temp)?,
    );
    if lines == 0 {
        writeln!(writer, "{header}")?
    }
    for item in &items[lines.saturating_sub(1)..] {
        let row = worker
            .audit(item)
            .with_context(|| format!("item {}", item["id"]))?;
        writeln!(writer, "{row}")?;
    }
    writer.flush()?;
    fs::rename(temp, path)?;
    Ok(())
}

fn select(input: &Inputs, index: usize, shards: usize, interleave: bool) -> Vec<&Value> {
    let items = &input.selected;
    if interleave {
        items.iter().skip(index).step_by(shards).collect()
    } else {
        let boundary = |i: usize| ((items.len() as u128 * i as u128) / shards as u128) as usize;
        items[boundary(index)..boundary(index + 1)].iter().collect()
    }
}

fn main() -> Result<()> {
    let options = Options::parse();
    let count = options.shards.unwrap_or(options.jobs);
    ensure!(
        options.jobs > 0 && count >= options.jobs && options.min_id <= options.max_id,
        "invalid jobs, shards or item range"
    );
    let inputs = Inputs::load(&options)?;
    let worker = || {
        Worker::new(
            &inputs.recipes,
            Vfs::new(&inputs.assets, inputs.source["vfsRoot"].as_str().unwrap()),
        )
    };
    if let Some(spec) = &options.shard {
        let (i, n) = spec
            .split_once('/')
            .context("--shard expects INDEX/COUNT")?;
        let (i, n): (usize, usize) = (i.parse()?, n.parse()?);
        ensure!(i < n, "invalid shard index");
        return run_shard(
            &inputs,
            &worker()?,
            &options.out,
            select(&inputs, i, n, options.interleave),
            true,
        );
    }
    if count == 1 && options.resume_dir.is_none() {
        return run_shard(
            &inputs,
            &worker()?,
            &options.out,
            inputs.selected.iter().collect(),
            false,
        );
    }
    let _lock = lock(&options.out)?;
    let parts = options
        .resume_dir
        .clone()
        .unwrap_or_else(|| suffix(&options.out, ".parts"));
    fs::create_dir_all(&parts)?;
    let paths: Vec<_> = (0..count)
        .map(|i| parts.join(format!("{i}.jsonl")))
        .collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| -> Result<()> {
        let threads: Vec<_> = (0..options.jobs)
            .map(|_| {
                scope.spawn(|| -> Result<()> {
                    let worker = worker()?;
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(path) = paths.get(i) else {
                            return Ok(());
                        };
                        run_shard(
                            &inputs,
                            &worker,
                            path,
                            select(&inputs, i, count, options.interleave),
                            true,
                        )?;
                    }
                })
            })
            .collect();
        for thread in threads {
            match thread.join() {
                Ok(result) => result?,
                Err(_) => bail!("audit worker panicked"),
            }
        }
        Ok(())
    })?;
    let temp = suffix(&options.out, ".tmp");
    let mut writer = BufWriter::new(File::create(&temp)?);
    let merged_items = (0..count).flat_map(|i| select(&inputs, i, count, options.interleave));
    writeln!(writer, "{}", source_header(&inputs, merged_items)?)?;
    for path in paths {
        let mut part = BufReader::new(File::open(path)?);
        part.read_line(&mut String::new())?;
        std::io::copy(&mut part, &mut writer)?;
    }
    writer.flush()?;
    fs::rename(temp, options.out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_discards_only_an_unfinished_line_and_checks_identity() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shard.tmp");
        let header =
            json!({"source":{"nativeSha256":"binary","recipeSha256":{"audit.js":"recipe"}}});
        let item = json!({"id": 22});
        let complete = format!("{header}\n{item}\n");
        let mut truncated = complete.as_bytes().to_vec();
        truncated.extend(b"{\"id\":\"\xe4\xb8");
        fs::write(&path, truncated).unwrap();
        assert!(previous(&path, &header, &[&item], true).is_err());
        assert_eq!(previous(&path, &header, &[&item], false).unwrap(), 2);
        assert_eq!(fs::read_to_string(&path).unwrap(), complete);
        assert!(previous(&path, &header, &[&json!({"id": 23})], true).is_err());
        assert!(previous(&path, &json!({"source":{}}), &[&item], true).is_err());
    }
}
