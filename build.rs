use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    build_windows_icon();
}

#[cfg(windows)]
fn build_windows_icon() {
    use image::{imageops::FilterType, ImageBuffer, ImageEncoder};

    const SIZE: u32 = 256;

    let mut canvas = ImageBuffer::from_pixel(SIZE, SIZE, image::Rgba([0, 0, 0, 0]));

    // Rounded, opaque navy tile with a restrained violet edge.
    for y in 0..SIZE {
        for x in 0..SIZE {
            if inside_rounded_rect(x as f32, y as f32, SIZE as f32, 47.0) {
                let t = y as f32 / (SIZE - 1) as f32;
                let fill = lerp_rgb([37, 31, 66], [11, 13, 27], t);
                let inner = inside_rounded_rect(x as f32, y as f32, SIZE as f32, 41.0);
                let color = if inner {
                    fill
                } else {
                    lerp_rgb([151, 120, 235], [73, 61, 135], t)
                };
                canvas.put_pixel(x, y, image::Rgba([color[0], color[1], color[2], 255]));
            }
        }
    }

    // Three stacked, folded planes form a compact LATCH symbol.
    fill_diamond(
        &mut canvas,
        [(128.0, 132.0), (215.0, 175.0), (128.0, 218.0), (41.0, 175.0)],
        [159, 101, 247],
        [80, 48, 163],
    );
    fill_diamond(
        &mut canvas,
        [(128.0, 91.0), (215.0, 134.0), (128.0, 177.0), (41.0, 134.0)],
        [190, 128, 255],
        [111, 70, 205],
    );
    fill_diamond(
        &mut canvas,
        [(128.0, 49.0), (215.0, 92.0), (128.0, 135.0), (41.0, 92.0)],
        [250, 249, 255],
        [179, 174, 242],
    );

    // Create a sharp, anti-aliased multi-size Windows icon and an RGBA
    // bitmap for Iced's native window/taskbar icon.
    let icon_64 = image::imageops::resize(&canvas, 64, 64, FilterType::Lanczos3);
    let icon_32 = image::imageops::resize(&canvas, 32, 32, FilterType::Lanczos3);

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            icon_64.as_raw(),
            64,
            64,
            image::ExtendedColorType::Rgba8,
        )
        .expect("encode LATCH PNG icon");

    // ICO directory header with a PNG-compressed 64x64 image (Vista+ format).
    let mut ico = Vec::with_capacity(22 + png.len());
    ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    ico.extend_from_slice(&[
        64, 64, 0, 0, // dimensions and palette
        1, 0,         // planes
        32, 0,        // bits per pixel
    ]);
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&png);

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let ico_path = out_dir.join("latch.ico");
    fs::write(&ico_path, ico).expect("write LATCH ICO");
    fs::write(out_dir.join("latch-32.rgba"), icon_32.into_raw())
        .expect("write LATCH RGBA icon");

    let mut resource = winres::WindowsResource::new();
    resource.set_icon(ico_path.to_str().expect("icon path is UTF-8"));
    resource.set("FileDescription", "LATCH Windows Command Palette");
    resource.set("ProductName", "LATCH");
    resource.set("ProductVersion", "0.0.0.13");
    resource
        .compile()
        .expect("embed LATCH icon in Windows executable");
}

fn inside_rounded_rect(x: f32, y: f32, size: f32, radius: f32) -> bool {
    let nearest_x = x.clamp(radius, size - radius);
    let nearest_y = y.clamp(radius, size - radius);
    let dx = x - nearest_x;
    let dy = y - nearest_y;
    dx * dx + dy * dy <= radius * radius
}

fn lerp_rgb(from: [u8; 3], to: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (from[0] as f32 + (to[0] as f32 - from[0] as f32) * t) as u8,
        (from[1] as f32 + (to[1] as f32 - from[1] as f32) * t) as u8,
        (from[2] as f32 + (to[2] as f32 - from[2] as f32) * t) as u8,
    ]
}

fn fill_diamond(
    image: &mut image::RgbaImage,
    points: [(f32, f32); 4],
    top: [u8; 3],
    bottom: [u8; 3],
) {
    let min_x = points.iter().map(|p| p.0).fold(f32::INFINITY, f32::min) as u32;
    let max_x = points.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max) as u32;
    let min_y = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min) as u32;
    let max_y = points.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max) as u32;

    for y in min_y..=max_y {
        let t = (y as f32 - min_y as f32) / (max_y - min_y).max(1) as f32;
        let color = lerp_rgb(top, bottom, t);
        for x in min_x..=max_x {
            if inside_polygon(x as f32 + 0.5, y as f32 + 0.5, &points) {
                image.put_pixel(x, y, image::Rgba([color[0], color[1], color[2], 255]));
            }
        }
    }
}

fn inside_polygon(x: f32, y: f32, points: &[(f32, f32); 4]) -> bool {
    let mut inside = false;
    let mut previous = points.len() - 1;
    for current in 0..points.len() {
        let (xi, yi) = points[current];
        let (xj, yj) = points[previous];
        let crosses = (yi > y) != (yj > y)
            && x < (xj - xi) * (y - yi) / ((yj - yi).abs().max(0.0001) * (if yj < yi { -1.0 } else { 1.0 })) + xi;
        if crosses {
            inside = !inside;
        }
        previous = current;
    }
    inside
}
