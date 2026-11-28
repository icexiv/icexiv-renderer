//! Export to bytes or a caller-supplied writer, independent of output storage.
use std::io::Write;

use anyhow::{Context, Result};
use physis::resource::Resource;

/// Extract one decompressed resource. Returns the number of bytes written.
pub fn extract_to_writer<R: Resource, W: Write>(
    resource: &mut R,
    path: &str,
    writer: &mut W,
) -> Result<usize> {
    let bytes = resource
        .read(path)
        .with_context(|| format!("reading {path}"))?;
    writer
        .write_all(&bytes)
        .with_context(|| format!("exporting {path}"))?;
    Ok(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::MemoryResource;
    use std::collections::HashMap;

    #[test]
    fn extracts_without_filesystem_or_runtime() {
        let mut resource =
            MemoryResource::new(HashMap::from([("test.bin".to_owned(), vec![1, 2, 3])]));
        let mut output = Vec::new();
        assert_eq!(
            extract_to_writer(&mut resource, "test.bin", &mut output).unwrap(),
            3
        );
        assert_eq!(output, [1, 2, 3]);
        assert!(extract_to_writer(&mut resource, "missing", &mut output).is_err());
    }

    #[test]
    fn output_errors_are_not_reported_as_success() {
        let mut resource =
            MemoryResource::new(HashMap::from([("test.bin".to_owned(), vec![1, 2, 3])]));
        let mut output = &mut [0_u8; 1][..];
        assert!(extract_to_writer(&mut resource, "test.bin", &mut output).is_err());
    }
}
