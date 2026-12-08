use anyhow::Result;
use std::{fs, sync::mpsc};
use wgpu as w;

pub fn read_pixels(
    device: &w::Device,
    queue: &w::Queue,
    texture: &w::Texture,
    size: w::Extent3d,
) -> Result<Vec<u8>> {
    let buffer = device.create_buffer(&w::BufferDescriptor {
        label: None,
        size: u64::from(4 * size.width * size.height),
        usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        texture.as_image_copy(),
        w::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size.width),
                rows_per_image: Some(size.height),
            },
        },
        size,
    );
    let submission = queue.submit([enc.finish()]);
    let (tx, rx) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(w::MapMode::Read, move |v| tx.send(v).unwrap());
    device.poll(w::PollType::Wait {
        submission_index: Some(submission),
        timeout: None,
    })?;
    rx.recv()??;
    Ok(buffer.slice(..).get_mapped_range().to_vec())
}

pub fn save(path: &std::path::Path, side: u32, pixels: &[u8]) -> Result<()> {
    let mut png = png::Encoder::new(fs::File::create(path)?, side, side);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(pixels)?;
    Ok(())
}
