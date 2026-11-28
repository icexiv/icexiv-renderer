use std::{fs::OpenOptions, io::Write, path::PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use icexiv_data::{export::extract_to_writer, game_data};
use physis::resource::SqPackResource;

/// FFXIV resource extraction and structured data export.
#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Game install root or its inner game directory.
    #[arg(long)]
    game_dir: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Extract one resource using its full internal path (no hash reversal).
    Extract {
        path: String,
        #[command(flatten)]
        output: Output,
    },
    /// Export a structured catalog as JSON.
    Export {
        #[arg(value_enum)]
        kind: Catalog,
        /// Caller-provided timestamp recorded in the exported package.
        #[arg(long)]
        generated_at: String,
        #[command(flatten)]
        output: Output,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Catalog {
    Craft,
    Weapons,
    Collection,
}

#[derive(clap::Args)]
struct Output {
    /// Destination file. Parent directories must already exist.
    #[arg(short, long)]
    output: PathBuf,
    /// Allow replacing an existing output file.
    #[arg(long)]
    force: bool,
}

impl Output {
    fn write(&self, bytes: &[u8]) -> Result<()> {
        let mut options = OpenOptions::new();
        options.write(true);
        if self.force {
            options.create(true).truncate(true);
        } else {
            options.create_new(true);
        }
        let mut file = options.open(&self.output).with_context(|| {
            format!(
                "opening {} (use --force to overwrite)",
                self.output.display()
            )
        })?;
        file.write_all(bytes)
            .with_context(|| format!("writing {}", self.output.display()))?;
        file.flush()?;
        Ok(())
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let game_dir = game_data::normalize_game_dir(&args.game_dir)?;
    match args.command {
        Command::Extract { path, output } => {
            let root = game_dir.to_str().context("game directory is not UTF-8")?;
            let mut resource = SqPackResource::from_existing(root);
            let mut bytes = Vec::new();
            extract_to_writer(&mut resource, &path, &mut bytes)?;
            output.write(&bytes)
        }
        Command::Export {
            kind,
            generated_at,
            output,
        } => {
            let bytes = match kind {
                Catalog::Craft => serde_json::to_vec_pretty(&game_data::export_craft_data(
                    &game_dir,
                    generated_at,
                )?)?,
                Catalog::Weapons => serde_json::to_vec_pretty(&game_data::export_weapon_catalog(
                    &game_dir,
                    generated_at,
                )?)?,
                Catalog::Collection => serde_json::to_vec_pretty(
                    &game_data::export_collection_catalog(&game_dir, generated_at)?,
                )?,
            };
            output.write(&bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_schema_and_extract_arguments_are_valid() {
        Args::command().debug_assert();
        let args = Args::try_parse_from([
            "icexiv-data",
            "--game-dir",
            "/game",
            "extract",
            "chara/test.bin",
            "-o",
            "test.bin",
        ])
        .unwrap();
        assert!(matches!(args.command, Command::Extract { .. }));
        assert!(Args::try_parse_from(["icexiv-data", "extract", "test.bin"]).is_err());
    }

    #[test]
    fn output_refuses_overwrite_unless_forced() {
        let path = std::env::temp_dir().join(format!(
            "icexiv-data-cli-{}-{}.bin",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut output = Output {
            output: path.clone(),
            force: false,
        };
        output.write(b"first").unwrap();
        assert!(output.write(b"second").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        output.force = true;
        output.write(b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        std::fs::remove_file(path).unwrap();
    }
}
