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
        }
        sounds += scd.sounds.len();
        tracks += scd.tracks.len();
        for sound in &scd.sounds {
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
