//! All primary indexes, framed by docs/verification/parity-100pct-and-tmb-ext/scan.py.
use super::pcb::triangles;
use crate::{
    assets::formats::tmb::{ExtendedSoundStart, parse_envelope},
    scene::eid,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
};

fn visit(tags: &[[u8; 4]], mut check: impl FnMut([u8; 4], u64, &[u8]) -> Result<()>) -> Result<()> {
    let mut input = BufReader::new(File::open(std::env::var("XIV_PARITY_CORPUS")?)?);
    let mut bytes = Vec::new();
    while !input.fill_buf()?.is_empty() {
        let mut h = [0; 16];
        input.read_exact(&mut h)?;
        let tag = h[..4].try_into()?;
        let key = u64::from_le_bytes(h[4..12].try_into()?);
        let len = u32::from_le_bytes(h[12..].try_into()?);
        if tags.contains(&tag) {
            ensure!(len <= 128 << 20);
            bytes.resize(len as usize, 0);
            input.read_exact(&mut bytes)?;
            check(tag, key, &bytes).with_context(|| format!("SqPack key {key:016x}"))?;
        } else {
            input.seek(SeekFrom::Current(i64::from(len)))?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a complete retail scan in XIV_PARITY_CORPUS"]
fn retail_eid_layouts_match_all_named_records() -> Result<()> {
    let mut versions = BTreeMap::new();
    visit(&[*b"EID "], |_, _, b| {
        let old = &b[4..8] == b"0001";
        let (stride, names, fields) = if old {
            (44, 28..44, 0)
        } else {
            (64, 0..32, 32)
        };
        let points = eid::points(b)?;
        let mut seen = BTreeSet::new();
        let mut expected = 0;
        for r in b[16..].chunks_exact(stride) {
            let id = u32::from_le_bytes(r[fields..fields + 4].try_into()?);
            let name = r[names.clone()].split(|b| *b == 0).next().unwrap();
            if name.is_empty() || !seen.insert(id) {
                continue;
            }
            let p = &points[expected];
            assert_eq!(p.id, id);
            assert_eq!(p.parent_bone.as_deref(), Some(std::str::from_utf8(name)?));
            for (i, value) in p.translate.into_iter().chain(p.rotate).enumerate() {
                assert_eq!(
                    value.to_le_bytes(),
                    r[fields + 4 + i * 4..fields + 8 + i * 4]
                );
            }
            expected += 1;
        }
        assert_eq!(expected, points.len());
        let (files, records) = versions.entry(b[4..8].to_vec()).or_insert((0, 0));
        *files += 1;
        *records += (b.len() - 16) / stride;
        Ok(())
    })?;
    assert_eq!(
        versions,
        BTreeMap::from([
            (b"0001".to_vec(), (27, 590)),
            (b"2101".to_vec(), (1655, 28731))
        ])
    );
    Ok(())
}

#[test]
#[ignore = "requires a complete retail scan in XIV_PARITY_CORPUS"]
fn retail_pcb_mesh_counts_and_winding_match_original_vertices() -> Result<()> {
    let mut versions = BTreeMap::<u8, (usize, usize)>::new();
    let mut checked = 0;
    let mut stale_count = 0;
    visit(&[*b"PCB "], |_, key, b| {
        let faces = triangles(b)?;
        let mut offsets = vec![16];
        let mut total = 0;
        while let Some(offset) = offsets.pop() {
            let node = &b[offset..];
            for child in node[8..16].chunks_exact(4) {
                let delta = u32::from_le_bytes(child.try_into()?) as usize;
                if delta != 0 {
                    offsets.push(offset + delta);
                }
            }
            total += if b[4] == 0 {
                u32::from_le_bytes(node[44..48].try_into()?) as usize
            } else {
                u16::from_le_bytes(node[42..44].try_into()?) as usize
            };
        }
        assert_eq!(faces.len(), total);
        stale_count += usize::from(total != u32::from_le_bytes(b[12..16].try_into()?) as usize);
        let (files, primitives) = versions.entry(b[4]).or_default();
        *files += 1;
        *primitives += faces.len();
        // Independent f64 reconstruction from the first leaf bounds, vertex words
        // and first three polygon bytes (v0 terrain, v1 furniture, v4 terrain).
        let (face, reference) = match key {
            0xc7838d590000cb39 => (
                0,
                [
                    [-111.85586, 25.36135, -384.],
                    [-116.00004, 25.59982, -384.],
                    [-111.84806, 25.34643, -383.78037],
                ],
            ),
            0x00d88688aca7b529 => (
                0,
                [
                    [-2., 5.999916, 0.386606],
                    [2.000068, 5.999916, 0.386606],
                    [-2., 6.5, 0.386606],
                ],
            ),
            0x1c6f32be01168064 => (
                0,
                [
                    [50.000004, 0., 49.999992],
                    [101.96035, 0., 80.09631],
                    [150., 0., 49.999992],
                ],
            ),
            0xb7f280b922b345c6 => (
                1,
                [
                    [-387.073395, -280.075989, 150.698822],
                    [-428.168365, -162.324951, 193.717316],
                    [-379.716675, -289.65332, 168.577011],
                ],
            ),
            0x698787e635c00e05 => (
                1,
                [
                    [-2.311685, 4.109801, 1.653117],
                    [-2.030569, -0.437580, 1.653117],
                    [-2.030569, 4.109801, 1.653117],
                ],
            ),
            _ => return Ok(()),
        };
        for (a, b) in faces[face].iter().flatten().zip(reference.iter().flatten()) {
            ensure!((a - b).abs() < 0.00005, "vertex {a} vs {b}");
        }
        checked += 1;
        Ok(())
    })?;
    eprintln!("PCB files and triangles by version {versions:?}");
    assert_eq!(checked, 5);
    assert_eq!(stale_count, 42);
    assert_eq!(
        versions,
        BTreeMap::from([
            (0, (294, 523257)),
            (1, (178287, 51887551)),
            (4, (121, 18916))
        ])
    );
    Ok(())
}

#[test]
#[ignore = "requires a complete retail scan in XIV_PARITY_CORPUS"]
fn retail_pcb_directories_preserve_order_and_validate_bounds() -> Result<()> {
    let (mut files, mut blocks) = (0, 0);
    visit(&[*b"LIST"], |_, _, b| {
        let ids = super::pcb::directory(b)?;
        let raw = b[32..]
            .chunks_exact(32)
            .map(|r| u32::from_le_bytes(r[..4].try_into().unwrap()));
        assert!(ids.iter().copied().eq(raw));
        files += 1;
        blocks += ids.len();
        Ok(())
    })?;
    assert_eq!((files, blocks), (542, 79638));
    Ok(())
}

#[test]
#[ignore = "requires a complete retail scan in XIV_PARITY_CORPUS"]
fn retail_tmlb_census_and_six_extended_layouts() -> Result<()> {
    let mut compact = 0;
    let mut wide = BTreeSet::new();
    let mut sound = 0;
    let mut tags = BTreeSet::new();
    let mut with_tracks = 0;
    visit(&[*b"TMLB"], |_, key, b| {
        let t = parse_envelope(b).map_err(anyhow::Error::msg)?;
        tags.extend(t.entries.iter().map(|e| e.tag));
        with_tracks += usize::from(t.entries.iter().any(|e| e.tag == *b"TMTR"));
        if !t.extended {
            let original = icexiv_data::tmb::Timeline::parse_sequence(b, Default::default())?;
            let [timeline] = original.as_slice() else {
                anyhow::bail!("expected a standalone timeline")
            };
            assert_eq!(t.tail, timeline.tail);
            assert!(
                t.entries
                    .iter()
                    .map(|e| (e.offset, e.tag, e.payload))
                    .eq(timeline
                        .entries
                        .iter()
                        .map(|e| (e.offset, e.tag, e.payload)))
            );
            compact += 1;
            return Ok(());
        }
        t.validate_extended_layout().map_err(anyhow::Error::msg)?;
        assert!(wide.insert(key));
        let expected = if key == 0x32037725e639161b { 9 } else { 6 };
        assert_eq!(t.entries.len(), expected);
        assert_eq!(t.entries[0].offset, 32);
        assert_eq!(&t.entries[0].tag, b"TMDH");
        let mut end = 32;
        for (i, e) in t.entries.iter().enumerate() {
            assert_eq!(e.offset, end);
            end += 8 + e.payload.len();
            if matches!(&e.tag, b"TMAL" | b"TMAC" | b"TMTR") {
                let expected_ids: &[u32] = match (expected, i) {
                    (9, 1) => &[2, 3],
                    (9, 2) => &[4],
                    (9, 3) => &[5],
                    (9, 4) => &[6],
                    (9, 5) => &[7],
                    (6, 1) => &[2],
                    (6, 2) => &[3],
                    (6, 3) => &[4],
                    _ => unreachable!(),
                };
                assert!(
                    t.extended_links(i)
                        .map_err(anyhow::Error::msg)?
                        .eq(expected_ids.iter().copied())
                );
            }
            if let Some(c) = t.extended_sound_start(i).map_err(anyhow::Error::msg)? {
                assert_eq!((key, i), (0x32037725e639161b, 7));
                assert_eq!(
                    c,
                    ExtendedSoundStart {
                        prefix: [0; 2],
                        id: 7,
                        layout_word: 1,
                        start: 0.,
                        duration: 1.,
                        flags: 64,
                        binding_word: 64169,
                        parameters: [0; 2]
                    }
                );
                sound += 1;
            }
        }
        assert_eq!(t.tail, &b[end..]);
        let mut malformed = b.to_vec();
        malformed[16] = 1;
        assert!(parse_envelope(&malformed).is_err());
        Ok(())
    })?;
    assert_eq!(
        (compact, sound, tags.len(), with_tracks),
        (24338, 1, 70, 24340)
    );
    assert_eq!(
        wide,
        BTreeSet::from([
            0x32037725e639161b,
            0xe343ca1b3ef262b0,
            0xe343ca1b3a07b28d,
            0xe343ca1bd8dba9f4,
            0xe343ca1b43d24d3b,
            0xe343ca1ba8e5f638
        ])
    );
    Ok(())
}

#[test]
fn retail_visor_gmp() -> Result<()> {
    use crate::assets::{Resource, SqPackResource, formats::gmp::*};
    let Ok(dir) = std::env::var("XIV_GAME_DIR") else {
        return Ok(());
    };
    let mut game = SqPackResource::from_existing(dir);
    let bytes = game.read(PATH)?;
    assert_eq!(bytes.len(), 19200);
    assert_eq!(&bytes[..8], &0x630000e08000007fu64.to_le_bytes());
    let table = Gmp::parse(&bytes).map_err(anyhow::Error::msg)?;
    let entries: Vec<_> = (1..10240).filter_map(|i| table.entry(i)).collect();
    assert_eq!(entries.len(), 2399);
    let enabled: Vec<_> = entries.into_iter().filter(|g| g.enabled()).collect();
    let smooth = enabled.iter().filter(|g| g.smooth()).count();
    let neutral = enabled.iter().filter(|g| g.scalar_byte() == 0xaa).count();
    let counts = (
        enabled.len(),
        smooth,
        enabled.len() - smooth,
        neutral,
        enabled.len() - neutral,
    );
    assert_eq!(counts, (267, 123, 144, 218, 49));
    eprintln!("GMP counts {counts:?}");
    for (set, raw, deg, smooth, byte) in [
        (2, 0xaa12c4b16b, [90, 75, 75], true, 0xaa),
        (36, 0xaa0000704b, [18, 7, 0], true, 0xaa),
        (836, 0xaa00000169, [90, 0, 0], false, 0xaa),
        (110, 0x3a00000003, [0; 3], true, 0x3a),
    ] {
        let g = table.entry(set).unwrap();
        assert_eq!(g.0, raw);
        assert!(g.enabled());
        assert_eq!(
            (g.degrees(), g.smooth(), g.scalar_byte()),
            (deg, smooth, byte)
        );
        assert_eq!(g.scalar(false), 1.);
        assert_eq!(g.scalar(true), if set == 110 { 0.3 } else { 1. });
        assert!(
            (g.angular_speed()
                - if smooth {
                    f32::from(deg[0]).to_radians() * 7.2
                } else {
                    -1.
                })
            .abs()
                < 1e-5
        );
        assert!(
            (g.scalar_speed()
                - if !smooth {
                    -1.
                } else if set == 110 {
                    5.
                } else {
                    0.
                })
            .abs()
                < 1e-5
        );
        eprintln!(
            "GMP {set} {raw:x} {deg:?} {smooth} {} {} {} {}",
            g.scalar(false),
            g.scalar(true),
            g.angular_speed(),
            g.scalar_speed()
        );
    }
    assert_eq!(table.entry(30).unwrap().degrees(), [380, 0, 0]);
    Ok(())
}
