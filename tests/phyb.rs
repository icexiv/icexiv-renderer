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
    let mut springs = 0;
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
            springs += s.springs.len();
            count += s.chains.len();
            for c in s.chains {
                stats[9] += c.nodes.len()
            }
        }
        stats[8] += count;
        *chains.entry(count).or_insert(0) += 1;
    }
    eprintln!("springs={springs}");
    assert!(springs >= 522 && stats[4] >= 176 && stats[5] >= 170);
    eprintln!("{stats:?} capsules={capsules:?} chains={chains:?}");
    assert!(stats[0] >= 10000 && stats[2] > 1000 && stats[8] > 10000);
}

#[test]
fn cn_phyb_collision_layout_and_masks() -> anyhow::Result<()> {
    use glam::Vec3;
    use icexiv_renderer::assets::storage::resource::{Resource, SqPackResource};
    let Ok(dir) = std::env::var("XIV_GAME_DIR") else {
        return Ok(());
    };
    let mut game = SqPackResource::from_existing(&dir);
    let load = |game: &mut SqPackResource, kind: &str, id: &str| {
        let path = format!("chara/human/c0201/skeleton/{kind}/{id}/phy_c0201{id}.phyb");
        Phyb::parse(&game.read(&path)?)
    };
    let hair = load(&mut game, "hair", "h0182")?;
    let back = hair
        .colliders
        .iter()
        .find(|c| c.name == "backhair_nplane")
        .unwrap();
    assert_eq!(back.bone, "j_sebo_c");
    assert!(back.offset.distance(Vec3::new(0., -0.07, 0.)) < 1e-5);
    assert!(
        matches!(back.shape,Shape::Plane{normal} if normal.distance(Vec3::new(0.01,-0.1,0.))<1e-5)
    );
    assert!(hair.simulators.iter().any(|s| {
        s.filters
            .first()
            .is_some_and(|f| f.name == back.name && f.side == 1)
            && s.chains
                .iter()
                .any(|c| c.nodes.iter().skip(1).any(|n| n.mask & 1 != 0))
    }));
    let cloak = load(&mut game, "top", "t8101")?;
    let c = cloak
        .colliders
        .iter()
        .find(|c| c.name == "cloak_ellipsoid")
        .unwrap();
    assert_eq!(c.bone, "j_sebo_c");
    assert!(c.offset.distance(Vec3::new(-0.04, 0.01, 0.)) < 1e-5);
    let Shape::Ellipsoid { axes } = c.shape else {
        panic!("missing ellipsoid")
    };
    for (axis, expected) in axes.into_iter().zip([0.143, 0.0913, 0.165]) {
        assert!((axis.length() * c.radius - expected).abs() < 1e-5);
    }
    let sim = &cloak.simulators[0];
    assert_eq!(sim.filters[1].name, c.name);
    assert_eq!(sim.filters[1].side, 1);
    assert!(
        sim.chains
            .iter()
            .flat_map(|c| &c.nodes)
            .all(|n| n.mask == 3)
    );
    let springs = load(&mut game, "top", "t0100")?;
    let links = &springs.simulators[0].springs;
    assert_eq!(links.len(), 4);
    assert_eq!(links[0].chains, [0, 1]);
    assert_eq!(links[0].nodes, [1, 1]);
    assert!((links[0].stretch - 0.2).abs() < 1e-5 && (links[0].compress - 0.05).abs() < 1e-5);
    Ok(())
}
