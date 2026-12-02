//! Win32 PCB binary-tree collision mesh. Mesh versions 1 and 4 store each
//! node's float vertices, quantized vertices and local-index triangles inline.
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

pub(crate) type Triangle = [[f32; 3]; 3];

fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn short(b: &[u8], i: usize) -> usize {
    usize::from(u16::from_le_bytes(b[i..i + 2].try_into().unwrap()))
}

pub(crate) fn triangles(bytes: &[u8]) -> Result<Vec<Triangle>> {
    let header = bytes.get(..16).context("truncated PCB header")?;
    ensure!(
        matches!(word(header, 4), 1 | 4),
        "unsupported PCB version {}",
        word(header, 4)
    );
    let node_count = u64::from(word(header, 8)) + 1;
    let prim_count = word(header, 12) as usize;
    ensure!(
        node_count <= (bytes.len() / 48) as u64 && prim_count <= bytes.len() / 12,
        "invalid PCB counts"
    );
    let mut output = Vec::new();
    let mut ranges = BTreeMap::new();
    let mut pending = vec![16usize];
    while let Some(start) = pending.pop() {
        let node = bytes
            .get(start..)
            .and_then(|b| b.get(..48))
            .context("truncated PCB node")?;
        let raw = short(node, 44);
        let packed = short(node, 40);
        let count = short(node, 42);
        ensure!(
            raw + packed <= 256 && output.len() + count <= prim_count,
            "invalid PCB node counts"
        );
        let raw_end = 48 + raw * 12;
        let packed_end = raw_end + packed * 6;
        let end = start
            .checked_add(packed_end + count * 12)
            .context("PCB length overflow")?;
        let data = bytes.get(start..end).context("truncated PCB geometry")?;
        ensure!(
            ranges
                .range(..end)
                .next_back()
                .is_none_or(|(_, &other_end)| other_end <= start),
            "overlapping PCB nodes"
        );
        ranges.insert(start, end);
        ensure!(ranges.len() as u64 <= node_count, "PCB node count exceeded");

        let mut verts = Vec::with_capacity(raw + packed);
        for v in data[48..raw_end].chunks_exact(12) {
            verts.push(std::array::from_fn(|k| f32::from_bits(word(v, k * 4))));
        }
        let min: [f32; 3] = std::array::from_fn(|k| f32::from_bits(word(node, 16 + k * 4)));
        let scale: [f32; 3] =
            std::array::from_fn(|k| (f32::from_bits(word(node, 28 + k * 4)) - min[k]) / 65535.0);
        for v in data[raw_end..packed_end].chunks_exact(6) {
            verts.push(std::array::from_fn(|k| {
                short(v, k * 2) as f32 * scale[k] + min[k]
            }));
        }
        ensure!(
            verts.iter().flatten().all(|x| x.is_finite()),
            "nonfinite PCB vertex"
        );
        for primitive in data[packed_end..].chunks_exact(12) {
            let [a, b, c] = [primitive[0], primitive[1], primitive[2]].map(usize::from);
            ensure!(
                a < verts.len() && b < verts.len() && c < verts.len(),
                "invalid PCB vertex index"
            );
            output.push([verts[a], verts[b], verts[c]]);
        }
        for field in [12, 8] {
            let offset = word(node, field) as usize;
            if offset != 0 {
                let child = start.checked_add(offset).context("PCB offset overflow")?;
                ensure!(
                    child >= end && child < bytes.len(),
                    "invalid PCB child offset"
                );
                pending.push(child);
            }
        }
    }
    ensure!(
        ranges.len() as u64 == node_count && output.len() == prim_count,
        "inconsistent PCB counts"
    );
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn node() -> Vec<u8> {
        let mut pcb = vec![0; 16 + 48 + 3 * 12 + 12];
        pcb[4..8].copy_from_slice(&4u32.to_le_bytes());
        pcb[12..16].copy_from_slice(&1u32.to_le_bytes());
        pcb[16 + 42..16 + 44].copy_from_slice(&1u16.to_le_bytes());
        pcb[16 + 44..16 + 46].copy_from_slice(&3u16.to_le_bytes());
        for (dst, value) in pcb[64..100]
            .chunks_exact_mut(4)
            .zip([0f32, 0., 0., 0., 2., 1., 1., 0., 0.])
        {
            dst.copy_from_slice(&value.to_le_bytes());
        }
        pcb[100..103].copy_from_slice(&[0, 1, 2]);
        pcb
    }
    #[test]
    fn validates_node_extents_and_local_indices() {
        assert_eq!(
            triangles(&node()).unwrap(),
            [[[0., 0., 0.], [0., 2., 1.], [1., 0., 0.]]]
        );
        for (index, value) in [(4, 5), (12, 2), (24, 52), (101, 3)] {
            let mut malformed = node();
            malformed[index] = value;
            assert!(triangles(&malformed).is_err());
        }
        let short = node();
        for end in 0..short.len() {
            assert!(triangles(&short[..end]).is_err());
        }
    }
}
