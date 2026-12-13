use super::*;
use crate::assets::formats::scd::Scd;
use std::{
    collections::BTreeMap,
    io::{BufRead, Read},
};

#[test]
#[ignore = "pipe scan.py into this test with --nocapture"]
fn retail_scd_census() -> Result<()> {
    let mut input = std::io::stdin().lock();
    let mut bytes = Vec::new();
    let mut sizes = BTreeMap::new();
    let mut codecs = BTreeMap::new();
    let mut samples = BTreeMap::new();
    let (mut files, mut sounds, mut tracks, mut errors) = (0, 0, 0, 0);
    let (mut timelines, mut linked, mut script_errors) = (0, 0, 0);
    let mut tags = BTreeMap::new();
    let mut unresolved = BTreeMap::new();
    let mut no_waves = 0;
    let mut programs = BTreeMap::new();
    let mut ops = BTreeMap::new();
    let mut filter_modes = BTreeMap::new();
    let mut cross_bank = 0;
    let mut random_attributes = BTreeMap::new();
    let mut kinds = BTreeMap::new();
    let mut hashes = std::collections::BTreeSet::new();
    let mut paths = std::collections::BTreeSet::new();
    let mut decode_errors = 0;
    let mut prefixes = BTreeMap::new();
    while !input.fill_buf()?.is_empty() {
        let mut hdr = [0; 8];
        input.read_exact(&mut hdr)?;
        let hash = word(&hdr, 0)?;
        bytes.resize(word(&hdr, 4)? as usize, 0);
        input.read_exact(&mut bytes)?;
        if bytes.starts_with(b"TMLB") {
            timelines += 1;
            if let Ok(envelope) = crate::assets::formats::tmb::parse_envelope(&bytes) {
                if envelope.extended {
                    continue;
                }
                let mut tracks = Vec::new();
                for e in envelope.entries {
                    if &e.tag == b"TMTR" {
                        tracks.push(half(e.payload, 0)?);
                    }
                    if matches!(&e.tag, b"C063" | b"C006" | b"C068" | b"C093" | b"C094") {
                        *tags
                            .entry((std::str::from_utf8(&e.tag)?.to_owned(), e.payload.len()))
                            .or_insert(0) += 1;
                        if &e.tag == b"C006" {
                            ensure!(word(e.payload, 12)? == 100);
                        }
                        if &e.tag == b"C063" {
                            ensure!(word(e.payload, 16)? == 0);
                        }
                    }
                }
                match crate::scene::timeline::script::Script::parse(&bytes, 0, &tracks) {
                    Ok(s) => {
                        linked += s.sounds().len();
                        for e in s.sounds() {
                            *prefixes
                                .entry(e.path.split('/').take(2).collect::<Vec<_>>().join("/"))
                                .or_insert(0) += 1;
                            paths.insert(path_hash(&e.path));
                        }
                    }
                    Err(e) => {
                        script_errors += 1;
                        if script_errors < 5 {
                            println!("script {hash:08x} {e}")
                        }
                    }
                }
            }
            continue;
        }
        files += 1;
        hashes.insert(hash);
        *sizes
            .entry(bytes.len() as i64 - word(&bytes, 16)? as i64)
            .or_insert(0) += 1;
        let scd = match Scd::parse(&bytes) {
            Ok(s) => s,
            Err(e) => {
                errors += 1;
                if errors < 20 {
                    println!("{hash:08x} {e}")
                }
                continue;
            }
        };
        if scd.waves.is_empty() {
            no_waves += 1;
        }
        for t in &scd.tracks {
            *programs.entry(t.first_opcode).or_insert(0) += 1;
            for (op, cmd) in t
                .commands()
                .with_context(|| format!("track in {hash:08x}"))?
            {
                use crate::assets::formats::scd::Command;
                match cmd {
                    Command::External(bank, _) | Command::InnerSound(bank, _)
                        if bank != scd.number =>
                    {
                        cross_bank += 1
                    }
                    Command::Filter { kind, .. } => *filter_modes.entry(kind).or_insert(0) += 1,
                    _ => {}
                }
                *ops.entry(op).or_insert(0) += 1;
            }
        }
        sounds += scd.sounds.len();
        tracks += scd.tracks.len();
        for sound in &scd.sounds {
            if matches!(sound.kind, 2 | 12) {
                *random_attributes
                    .entry(format!("{:#x}", sound.attributes))
                    .or_insert(0) += 1;
            }
            *kinds.entry(sound.kind).or_insert(0) += 1;
            for r in &sound.routes {
                if r.track as usize >= scd.tracks.len() || r.wave as usize >= scd.waves.len() {
                    *unresolved.entry(r.wave).or_insert(0) += 1;
                }
            }
        }
        for (index, w) in scd.waves.iter().enumerate() {
            *codecs.entry(w.codec).or_insert(0) += 1;
            if !matches!(w.codec, 6 | 12) {
                continue;
            }
            let key = (w.codec, w.format[0], w.channels, w.loop_offsets[1] != 0);
            let count = samples.entry(key).or_insert(0);
            if !matches!(hash, 0x966a03be | 0xf205f7a9 | 0x9142a808)
                && (*count >= 2 || w.data.len() > 500000)
            {
                continue;
            }
            let audio = match w.decode() {
                Ok(a) => a,
                Err(e) => {
                    decode_errors += 1;
                    println!("{hash:08x} {index} {key:?} {e}");
                    continue;
                }
            };
            let s = &audio.samples_f32;
            ensure!(s.iter().all(|x| x.is_finite()));
            let peak = s.iter().map(|x| x.abs()).fold(0f32, f32::max);
            let rms =
                (s.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / s.len() as f64).sqrt();
            if peak > 0. && rms > 0. {
                println!(
                    "{hash:08x} {index} {key:?} {} {} {:?} {:?} {peak:.6} {rms:.6}",
                    audio.sample_rate,
                    s.len() / audio.channels as usize,
                    audio.loop_start,
                    audio.loop_end
                );
                *count += 1;
            }
        }
    }
    println!(
        "cross-bank {cross_bank} filters {filter_modes:?} random attributes {random_attributes:?}"
    );
    println!(
        "{timelines} timelines {tags:?} {linked} linked sounds {script_errors} script errors {unresolved:?} unresolved routes"
    );
    println!(
        "{files} files {sounds} sounds {tracks} tracks {codecs:?} errors {errors} sizes {sizes:?} decoded {samples:?}"
    );
    println!(
        "{no_waves} without waves {programs:?} track headers {prefixes:?} linked paths {}/{} found",
        paths.intersection(&hashes).count(),
        paths.len()
    );
    println!("Sound types {kinds:?}, Track commands {ops:?}");
    ensure!(files > 0 && errors == 0 && decode_errors == 0 && script_errors == 0);
    for codec in [6, 12] {
        ensure!(
            samples
                .iter()
                .any(|(key, count)| key.0 == codec && *count > 0)
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires selected retail scan.py records on stdin"]
fn retail_c063_to_wave_and_actor_parameters() -> Result<()> {
    use crate::scene::timeline::{ActionPlayer, script::Script};
    let mut input = std::io::stdin().lock();
    let mut files = BTreeMap::new();
    while !input.fill_buf()?.is_empty() {
        let mut hdr = [0; 8];
        input.read_exact(&mut hdr)?;
        let mut bytes = vec![0; word(&hdr, 4)? as usize];
        input.read_exact(&mut bytes)?;
        files.insert(word(&hdr, 0)?, bytes);
    }
    for (key, hash, frame) in [
        (0xd1686539, 0x9142a808, 2),
        (0x314f50ba, 0xf205f7a9, 6),
        (0x2606ce16, 0x966a03be, 19),
    ] {
        let script = Script::parse(&files[&key], 0, &[])?;
        let preview = serde_json::from_str(r#"{"units_per_second":30,"bindings":[]}"#)?;
        let (mut player, _) = ActionPlayer::load(vec![], preview, |_| unreachable!())?;
        player.set_script(script);
        player.advance_to((frame - 1) as f64 / 30.)?;
        player.visit_sounds(|_| panic!("early trigger"));
        player.advance_to(frame as f64 / 30.)?;
        let mut fired = Vec::new();
        player.visit_sounds(|e| fired.push(e.clone()));
        player.visit_sounds(|_| panic!("duplicate trigger"));
        assert_eq!(fired.len(), 1);
        let event = &fired[0];
        assert_eq!(event.frame, frame);
        let crc = path_hash(&event.path);
        assert_eq!(crc, hash);
        if key == 0x314f50ba {
            assert_eq!(player.script_frame(event.actor, 1).unwrap().c006, Some(100));
        }
        let wave = event.decode(&files[&hash], 0);
        if key == 0x2606ce16 {
            assert!(wave.is_err());
            continue;
        }
        let a = wave?;
        let peak = a.samples_f32.iter().map(|x| x.abs()).fold(0f32, f32::max);
        ensure!(peak > 0. && peak.is_finite());
        println!(
            "{event:?} {} Hz {} ch {} frames peak {peak}",
            a.sample_rate,
            a.channels,
            a.samples_f32.len() / a.channels as usize
        );
    }
    let fade = Script::parse(&files[&0x7fcc5600], 0, &[])?;
    assert_eq!(fade.actor_frame(2, 1, 50.).rgba, [1.; 4]);
    let tint = Script::parse(&files[&0xe454d76c], 0, &[])?;
    let rgba = tint.actor_frame(3, 1, 24.).rgba;
    assert!((rgba[0] - 0.8425).abs() < 1e-5);
    for (hash, i, points) in [
        (0x910980f1, 0, (0, 352800)),
        (0x275e567d, 15, (22144, 232320)),
    ] {
        let a = Scd::parse(&files[&hash])?.waves[i].decode()?;
        assert_eq!(a.loop_start.zip(a.loop_end), Some(points));
        assert!(a.samples_f32.iter().any(|x| x.abs() > 0.001));
    }
    Ok(())
}

fn path_hash(path: &str) -> u32 {
    let mut crc = u32::MAX;
    for b in path.bytes() {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb88320 } else { 0 };
        }
    }
    crc
}

#[test]
#[ignore = "pipe retail SqPack scan.py into this test with --nocapture"]
fn retail_hca_census() -> Result<()> {
    let mut input = std::io::stdin().lock();
    let mut bytes = vec![];
    let mut total = 0;
    let mut failures = 0;
    while !input.fill_buf()?.is_empty() {
        let mut hdr = [0; 8];
        input.read_exact(&mut hdr)?;
        let hash = word(&hdr, 0)?;
        bytes.resize(word(&hdr, 4)? as usize, 0);
        input.read_exact(&mut bytes)?;
        if !bytes.starts_with(b"SEDB") {
            continue;
        }
        let scd = Scd::parse(&bytes)?;
        for (i, w) in scd.waves.iter().enumerate().filter(|(_, w)| w.codec == 26) {
            total += 1;
            let d = hca::header(w, None)?;
            let a = match w.decode() {
                Ok(a) => a,
                Err(e) => {
                    println!("FAIL {hash:08x} {i} {e:#}");
                    failures += 1;
                    continue;
                }
            };
            let s = &a.samples_f32;
            let peak = s.iter().map(|x| x.abs()).fold(0f32, f32::max);
            let rms =
                (s.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / s.len() as f64).sqrt();
            if (hash, i) == (0x76a12e26, 0) {
                // A real encoded silent placeholder. Check every byte between sync and CRC.
                let mut raw = w.data.to_vec();
                unmask(&mut raw, w.data.len(), d.header_size as usize);
                ensure!(
                    raw.chunks_exact(d.frame_size as usize)
                        .all(|b| b[2..b.len() - 2].iter().all(|&x| x == 0))
                );
                ensure!(peak == 0. && rms == 0.);
            } else if !(peak > 0. && rms > 0. && rms.is_finite()) {
                failures += 1;
            }
            if (hash, i) == (0x9ecb1ff3, 0) {
                let mut path = String::new();
                for (x, window) in s.chunks(s.len().div_ceil(800)).enumerate() {
                    let (lo, hi) = window
                        .iter()
                        .fold((0f32, 0f32), |(a, b), &v| (a.min(v), b.max(v)));
                    path.push_str(&format!(
                        "M{x} {:.1}V{:.1}",
                        100. - hi * 96.,
                        100. - lo * 96.
                    ));
                }
                println!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 200"><title>9ecb1ff3 / 0 · 44100 Hz</title><path stroke="#128580" d="{path}"/></svg>"##
                );
            }
            println!(
                "HCA,{hash:08x},{i},{:04x},{},{},{},{},{},{},{},{},{},{},{},{peak:.8},{rms:.8}",
                d.version,
                d.header_size,
                d.ciph_type,
                d.channels,
                d.sample_rate,
                d.frame_size,
                d.frame_count,
                d.encoder_delay,
                d.encoder_padding,
                s.len() / a.channels as usize,
                a.loop_start.map_or(String::new(), |p| p.to_string()),
                a.loop_end.map_or(String::new(), |p| p.to_string())
            );
        }
    }
    assert_eq!((total, failures), (733, 0));
    Ok(())
}

#[test]
#[ignore = "pipe selected SCD records from scan.py"]
fn retail_scd_seeded_mix() -> Result<()> {
    let mut input = std::io::stdin().lock();
    let mut seen = std::collections::BTreeSet::new();
    while !input.fill_buf()?.is_empty() {
        let mut hdr = [0; 8];
        input.read_exact(&mut hdr)?;
        let hash = word(&hdr, 0)?;
        let mut b = vec![0; word(&hdr, 4)? as usize];
        input.read_exact(&mut b)?;
        let mut scd = Scd::parse(&b)?;
        let mix = mix::Mix {
            sample_rate: 48000,
            frames: 96000,
            seed: 42,
            trigger: 0,
            spatial: Default::default(),
        };
        let pcm = mix.render(&scd, 0)?.samples_f32;
        assert_eq!(pcm, mix.render(&scd, 0)?.samples_f32);
        let peak = pcm.iter().map(|v| v.abs()).fold(0f32, f32::max);
        let rms =
            (pcm.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / pcm.len() as f64).sqrt();
        println!(
            "{hash:08x} kind {} peak {peak:.8} rms {rms:.8}",
            scd.sounds[0].kind
        );
        ensure!(peak > 0. && rms > 0.);
        let variant = match hash {
            0x2fb75928 => {
                scd.sounds[0].routes.truncate(1);
                mix
            }
            0xfd5cf972 => mix::Mix { trigger: 1, ..mix },
            _ => mix::Mix { seed: 1234, ..mix },
        };
        ensure!(pcm != variant.render(&scd, 0)?.samples_f32);
        if hash == 0x5053fd4a {
            // Seed 42 selects group 0, comprising Wave 25 and 28.
            scd.sounds[0].routes.remove(1);
            ensure!(pcm != mix.render(&scd, 0)?.samples_f32);
        }
        seen.insert(hash);
    }
    ensure!(
        seen == [0x2fb75928, 0xfd5cf972, 0x86b736d0, 0x8692efc6, 0x5053fd4a]
            .into_iter()
            .collect()
    );
    Ok(())
}

/// Exhaustive decode, parallel across banks, bounded by one bank per worker.
#[test]
#[ignore = "full scan.py input, use optimized test profile"]
fn retail_all_nonempty_waves() -> Result<()> {
    let summary = std::sync::Mutex::new(BTreeMap::<u32, (usize, usize, usize)>::new());
    let stdin = std::io::stdin();
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for _ in 0..6 {
            workers.push(scope.spawn(|| -> Result<()> {
                let mut bytes = Vec::new();
                loop {
                    let mut hdr = [0; 8];
                    {
                        let mut input = stdin.lock();
                        if input.fill_buf()?.is_empty() {
                            return Ok(());
                        }
                        input.read_exact(&mut hdr)?;
                        bytes.resize(word(&hdr, 4)? as usize, 0);
                        input.read_exact(&mut bytes)?;
                    }
                    if !bytes.starts_with(b"SEDB") {
                        continue;
                    }
                    let hash = word(&hdr, 0)?;
                    for (i, w) in Scd::parse(&bytes)?.waves.iter().enumerate() {
                        if w.codec == u32::MAX {
                            continue;
                        }
                        let result = w.decode().and_then(|audio| {
                            let s = &audio.samples_f32;
                            ensure!(
                                !s.is_empty() && s.iter().all(|x| x.is_finite()),
                                "empty or nonfinite PCM"
                            );
                            Ok(s.iter().all(|&x| x == 0.))
                        });
                        let mut counts = summary.lock().unwrap();
                        let entry = counts.entry(w.codec).or_default();
                        entry.0 += 1;
                        match result {
                            Ok(true) => entry.1 += 1,
                            Ok(false) => {}
                            Err(e) => {
                                entry.2 += 1;
                                println!("FAIL {hash:08x} {i} {} {e:#}", w.codec);
                            }
                        }
                    }
                }
            }));
        }
        for worker in workers {
            worker.join().unwrap()?;
        }
        Ok::<_, anyhow::Error>(())
    })?;
    let counts = summary.into_inner().unwrap();
    println!("codec (total, silent, errors) {counts:?}");
    ensure!(
        counts.values().map(|v| v.0).sum::<usize>() == 168105 && counts.values().all(|v| v.2 == 0)
    );
    Ok(())
}
