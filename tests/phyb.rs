#![cfg(not(target_arch = "wasm32"))]
use icexiv_renderer::assets::formats::phyb::{Phyb, Shape};
use std::{collections::BTreeMap, process::Command};
#[test]
fn cn_phyb_corpus_decodes() {
    if std::env::var_os("XIV_GAME_DIR").is_none() {
        return;
    }
    let dump = Command::new("python3")
        .arg("tests/support/phyb_corpus.py")
        .output()
        .unwrap();
    assert!(
        dump.status.success(),
        "{}",
        String::from_utf8_lossy(&dump.stderr)
    );
    let mut data = dump.stdout.as_slice();
    let mut stats = [0usize; 10];
    let mut capsules = BTreeMap::new();
    let mut chains = BTreeMap::new();
    while !data.is_empty() {
        let size = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let b = &data[4..4 + size];
        data = &data[4 + size..];
        let p = Phyb::parse(b)
            .unwrap_or_else(|e| panic!("file {} {:?}: {e}", stats[0], &b[..b.len().min(24)]));
        stats[0] += 1;
        stats[1] += usize::from(size == 12);
        let mut n = 0;
        for c in p.colliders {
            let i = match c.shape {
                Shape::Capsule { .. } => {
                    n += 1;
                    2
                }
                Shape::Sphere => 3,
                Shape::Plane { .. } => 4,
                Shape::Ellipsoid { .. } => 5,
                Shape::ThreePointPlane { .. } => 6,
            };
            stats[i] += 1;
        }
        *capsules.entry(n).or_insert(0) += 1;
        let mut count = 0;
        for s in p.simulators {
            stats[7] += 1;
            count += s.chains.len();
            for c in s.chains {
                stats[9] += c.nodes.len()
            }
        }
        stats[8] += count;
        *chains.entry(count).or_insert(0) += 1;
    }
    eprintln!("{stats:?} capsules={capsules:?} chains={chains:?}");
    assert!(stats[0] >= 10000 && stats[2] > 1000 && stats[8] > 10000);
}
