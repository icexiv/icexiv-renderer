//! Little-endian character physics. Simulator references are relative to the
//! first simulator, not the file header. Names may have non-UTF8 padding.
use anyhow::{Context, Result, ensure};
use glam::Vec3;

#[derive(Default, Debug, Clone)]
pub struct Phyb {
    pub colliders: Vec<Collider>,
    pub simulators: Vec<Simulator>,
}
#[derive(Debug, Clone)]
pub struct Collider {
    pub name: String,
    pub bone: String,
    pub offset: Vec3,
    pub radius: f32,
    pub shape: Shape,
}
#[derive(Debug, Clone)]
pub enum Shape {
    Capsule {
        end_bone: String,
        end_offset: Vec3,
    },
    Sphere,
    Plane {
        normal: Vec3,
    },
    Ellipsoid {
        axes: [Vec3; 3],
    },
    ThreePointPlane {
        points: [Vec3; 2],
        bindings: [u8; 64],
    },
}
#[derive(Debug, Clone)]
pub struct Filter {
    pub name: String,
    pub side: u32,
}
#[derive(Debug, Clone)]
pub struct Simulator {
    pub group: u8,
    pub flags: u8,
    pub gravity: Vec3,
    pub wind: Vec3,
    pub iterations: u16,
    pub collision_iterations: u16,
    pub filters: Vec<Filter>,
    pub chains: Vec<Chain>,
    pub springs: Vec<Spring>,
}
#[derive(Debug, Clone)]
pub struct Spring {
    pub chains: [u16; 2],
    pub nodes: [u16; 2],
    pub stretch: f32,
    pub compress: f32,
}
#[derive(Debug, Clone)]
pub struct Chain {
    pub damping: f32,
    pub speed: f32,
    pub friction: f32,
    pub collision_damping: f32,
    pub repulsion: f32,
    pub tip: Vec3,
    pub kind: u32,
    pub filters: Vec<Filter>,
    pub nodes: Vec<Node>,
}
#[derive(Debug, Clone, Default)]
pub struct Node {
    pub bone: String,
    pub radius: f32,
    pub attraction: f32,
    pub wind: f32,
    pub gravity: f32,
    pub cone: f32,
    pub axis: Vec3,
    pub plane: Vec3,
    pub mask: u32,
    pub continuous: u32,
}

// All field reads below are within a fixed, pre-checked record.
fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn short(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap())
}
fn float(b: &[u8], i: usize) -> Result<f32> {
    let v = f32::from_bits(word(b, i));
    ensure!(v.is_finite(), "nonfinite PHYB parameter");
    Ok(v)
}
fn vec3(b: &[u8], i: usize) -> Result<Vec3> {
    Ok(Vec3::new(float(b, i)?, float(b, i + 4)?, float(b, i + 8)?))
}
fn name(b: &[u8], i: usize) -> String {
    String::from_utf8_lossy(b[i..i + 32].split(|x| *x == 0).next().unwrap()).into_owned()
}
fn records(
    b: &[u8],
    off: u32,
    count: usize,
    stride: usize,
) -> Result<std::slice::ChunksExact<'_, u8>> {
    let data = if count == 0 {
        &[][..]
    } else {
        b.get(off as usize..)
            .and_then(|s| s.get(..count.checked_mul(stride)?))
            .context("truncated PHYB table")?
    };
    Ok(data.chunks_exact(stride))
}
fn filters(b: &[u8], off: u32, n: usize) -> Result<Vec<Filter>> {
    ensure!(n <= 32, "PHYB collision mask overflow");
    Ok(records(b, off, n, 36)?
        .map(|r| Filter {
            name: name(r, 0),
            side: word(r, 32),
        })
        .collect())
}
impl Phyb {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut out = Self::default();
        if bytes == [0, 0, 0, 0, 12, 0, 0, 0, 12, 0, 0, 0] {
            return Ok(out);
        }
        ensure!(
            bytes.len() >= 16 && word(bytes, 0) == 0x01000001 && word(bytes, 8) == 16,
            "unsupported PHYB header"
        );
        let sim = word(bytes, 12) as usize;
        let collision = bytes.get(16..sim).context("invalid PHYB offset")?;
        if !collision.is_empty() {
            ensure!(collision.len() >= 8, "short collision header");
            let mut at = 8;
            for (kind, stride) in [124, 116, 92, 168, 80].into_iter().enumerate() {
                let n = collision[kind] as usize;
                for r in records(collision, at as u32, n, stride)? {
                    let (pos, shape) = match kind {
                        0 => (
                            96,
                            Shape::Capsule {
                                end_bone: name(r, 64),
                                end_offset: vec3(r, 108)?,
                            },
                        ),
                        1 => (
                            100,
                            Shape::Ellipsoid {
                                axes: [vec3(r, 64)?, vec3(r, 76)?, vec3(r, 88)?],
                            },
                        ),
                        2 => (
                            64,
                            Shape::Plane {
                                normal: vec3(r, 76)?,
                            },
                        ),
                        3 => (
                            128,
                            Shape::ThreePointPlane {
                                bindings: r[64..128].try_into()?,
                                points: [vec3(r, 140)?, vec3(r, 152)?],
                            },
                        ),
                        _ => (64, Shape::Sphere),
                    };
                    out.colliders.push(Collider {
                        name: name(r, 0),
                        bone: name(r, 32),
                        offset: vec3(r, pos)?,
                        radius: float(r, stride - 4)?,
                        shape,
                    });
                }
                at += n * stride;
            }
            ensure!(at == collision.len(), "unexpected PHYB collision length");
        }
        if word(bytes, 4) & 2 == 0 {
            return Ok(out);
        }
        let table = &bytes[sim..];
        ensure!(table.len() >= 4, "missing PHYB simulator count");
        let n = word(table, 0) as usize;
        ensure!(n <= 256, "excessive PHYB simulator count");
        let b = &table[4..];
        let mut budget = 65536usize;
        for s in records(b, 0, n, 72)? {
            let mut chains = Vec::new();
            for c in records(b, word(s, 48), s[2] as usize, 48)? {
                let count = short(c, 2) as usize;
                budget = budget
                    .checked_sub(1 + count + short(c, 0) as usize)
                    .context("excessive PHYB chains")?;
                let mut nodes = Vec::new();
                for p in records(b, word(c, 44), count, 84)? {
                    nodes.push(Node {
                        bone: name(p, 0),
                        radius: float(p, 32)?,
                        attraction: float(p, 36)?,
                        wind: float(p, 40)?,
                        gravity: float(p, 44)?,
                        cone: float(p, 48)?,
                        axis: vec3(p, 52)?,
                        plane: vec3(p, 64)?,
                        mask: word(p, 76),
                        continuous: word(p, 80),
                    });
                }
                chains.push(Chain {
                    damping: float(c, 4)?,
                    speed: float(c, 8)?,
                    friction: float(c, 12)?,
                    collision_damping: float(c, 16)?,
                    repulsion: float(c, 20)?,
                    tip: vec3(c, 24)?,
                    kind: word(c, 36),
                    filters: filters(b, word(c, 40), short(c, 0) as usize)?,
                    nodes,
                });
            }
            let mut springs = Vec::new();
            for p in records(b, word(s, 64), s[6] as usize, 16)? {
                for k in [0, 2] {
                    let chain = chains
                        .get(short(p, k) as usize)
                        .context("invalid PHYB spring chain")?;
                    ensure!(
                        (short(p, k + 4) as usize) < chain.nodes.len(),
                        "invalid PHYB spring node"
                    );
                }
                springs.push(Spring {
                    chains: [short(p, 0), short(p, 2)],
                    nodes: [short(p, 4), short(p, 6)],
                    stretch: float(p, 8)?,
                    compress: float(p, 12)?,
                });
            }
            out.simulators.push(Simulator {
                group: s[37],
                flags: s[36],
                gravity: vec3(s, 8)?,
                wind: vec3(s, 20)?,
                iterations: short(s, 32),
                collision_iterations: short(s, 34),
                filters: filters(b, word(s, 40), s[0] as usize)?,
                chains,
                springs,
            });
        }
        Ok(out)
    }
}
#[test]
fn phyb_rejects_truncated_and_wrapping_offsets() {
    let mut b = [0u8; 92];
    b[0] = 1;
    b[3] = 1;
    b[4] = 2;
    b[8] = 16;
    b[12] = 16;
    b[16] = 1;
    b[22] = 1;
    b[68..72].fill(255);
    for end in 0..=b.len() {
        assert!(Phyb::parse(&b[..end]).is_err());
    }
}
