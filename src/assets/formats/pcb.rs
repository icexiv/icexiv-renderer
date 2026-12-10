//! Win32 PCB binary-tree collision mesh. Mesh versions 0, 1 and 4 store each
//! node's float vertices, quantized vertices and local-index triangles inline.
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;

pub(crate) type Triangle = [[f32; 3]; 3];

fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn short(b: &[u8], i: usize) -> usize {
    usize::from(u16::from_le_bytes(b[i..i + 2].try_into().unwrap()))
}

/// A list.pcb row stores the mesh ID, six little-endian f32 bounds, then padding.
pub(crate) fn directory(bytes: &[u8]) -> Result<Vec<u32>> {
    let head = bytes.get(..32).context("truncated terrain PCB directory")?;
    let count = word(head, 0) as usize;
    ensure!(
        count <= 16_384 && bytes.len() == (count + 1) * 32,
        "invalid terrain PCB directory"
    );
    let mut seen = BTreeSet::new();
    let mut ids = Vec::with_capacity(count);
    for row in bytes[32..].chunks_exact(32) {
        let id = word(row, 0);
        ensure!(seen.insert(id), "duplicate terrain PCB directory entry");
        for axis in 0..3 {
            let min = f32::from_bits(word(row, 4 + axis * 4));
            let max = f32::from_bits(word(row, 16 + axis * 4));
            ensure!(
                min.is_finite() && max.is_finite() && min <= max,
                "invalid PCB block bounds"
            );
        }
        ids.push(id);
    }
    Ok(ids)
}

pub(crate) fn triangles(bytes: &[u8]) -> Result<Vec<Triangle>> {
    let header = bytes.get(..16).context("truncated PCB header")?;
    ensure!(word(header, 0) == 0, "expected a PCB mesh");
    let version = word(header, 4);
    ensure!(
        matches!(version, 0 | 1 | 4),
        "unsupported PCB version {}",
        word(header, 4)
    );
    let node_count = u64::from(word(header, 8)) + 1;
    let prim_count = word(header, 12) as usize;
    ensure!(
        node_count <= (bytes.len() / 48) as u64 && prim_count <= bytes.len() / 6,
        "invalid PCB counts"
    );
    let mut output = Vec::new();
    // Child pointers bound each physical node. Retail v1 resources contain both six- and twelve-byte
    // polygons without a distinct version word.
    let mut starts = BTreeSet::new();
    let mut pending = vec![16usize];
    let mut traversal = Vec::new();
    while let Some(start) = pending.pop() {
        let node = bytes
            .get(start..)
            .and_then(|b| b.get(..48))
            .context("truncated PCB node")?;
        ensure!(
            starts.insert(start) && starts.len() as u64 <= node_count,
            "repeated PCB node"
        );
        traversal.push(start);
        for field in [12, 8] {
            let offset = word(node, field) as usize;
            if offset != 0 {
                ensure!(offset >= 48, "overlapping PCB child");
                pending.push(start.checked_add(offset).context("PCB offset overflow")?);
            }
        }
    }
    ensure!(
        starts.len() as u64 == node_count,
        "inconsistent PCB node count"
    );
    starts.insert(bytes.len());
    let mut total_faces = 0usize;
    let mut compact = false;
    let mut wide = false;
    let mut nodes = Vec::with_capacity(traversal.len());
    for start in traversal {
        let limit = *starts
            .range((start + 1)..)
            .next()
            .context("missing node extent")?;
        let data = &bytes[start..limit];
        let node = data.get(..48).context("overlapping PCB nodes")?;
        let (raw, packed, count) = if version == 0 {
            (0, word(node, 40) as usize, word(node, 44) as usize)
        } else {
            (short(node, 44), short(node, 40), short(node, 42))
        };
        ensure!(
            raw + packed <= 256 && count <= prim_count - total_faces,
            "invalid PCB node counts"
        );
        total_faces += count;
        let raw_end = 48 + raw * 12;
        let packed_end = raw_end + packed * 6;
        let primitives = data.get(packed_end..).context("truncated PCB vertices")?;
        if version == 1 && count > 0 {
            let short_end = count * 6;
            let long_end = count * 12;
            if primitives.len() < long_end {
                compact = true;
            } else if primitives[short_end..long_end].iter().any(|&b| b != 0) {
                wide = true;
            }
        }
        nodes.push((data, raw, packed, count, raw_end, packed_end));
    }
    ensure!(!(compact && wide), "inconsistent PCB polygon widths");
    let primitive_size = if version == 4 || wide { 12 } else { 6 };
    for (data, raw, packed, count, raw_end, packed_end) in nodes {
        let node = &data[..48];
        let primitives = data
            .get(packed_end..)
            .and_then(|p| p.get(..count * primitive_size))
            .context("truncated PCB polygons")?;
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
        for primitive in primitives.chunks_exact(primitive_size) {
            let [a, b, c] = [primitive[0], primitive[1], primitive[2]].map(usize::from);
            ensure!(
                a < verts.len() && b < verts.len() && c < verts.len(),
                "invalid PCB vertex index"
            );
            output.push([verts[a], verts[b], verts[c]]);
        }
    }
    // Some retail v1 headers include more primitives than were serialized in
    // the nodes. Only node counts own geometry.
    ensure!(
        version == 1 || output.len() == prim_count,
        "inconsistent PCB primitive count"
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
