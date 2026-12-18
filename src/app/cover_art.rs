use image::RgbaImage;

pub fn crop_to_fit(image: RgbaImage, target_width: u32, target_height: u32) -> RgbaImage {
    let (width, height) = image.dimensions();
    let crop_width = (u64::from(height) * u64::from(target_width) / u64::from(target_height))
        .clamp(1, u64::from(width)) as u32;
    let crop_height = (u64::from(width) * u64::from(target_height) / u64::from(target_width))
        .clamp(1, u64::from(height)) as u32;
    if (width, height) == (crop_width, crop_height) {
        return image;
    }
    image::imageops::crop_imm(
        &image,
        (width - crop_width) / 2,
        (height - crop_height) / 2,
        crop_width,
        crop_height,
    )
    .to_image()
}

pub fn round_corners(image: &mut RgbaImage, ratio: f32) {
    let (width, height) = image.dimensions();
    let radius = width.min(height) as f32 * ratio;
    if radius < 1.0 {
        return;
    }
    let extent = radius.ceil() as u32;
    for y in 0..extent {
        for x in 0..extent {
            let dx = (radius - x as f32 - 0.5).max(0.0);
            let dy = (radius - y as f32 - 0.5).max(0.0);
            let coverage = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            if coverage >= 1.0 {
                continue;
            }
            for (px, py) in [(x, y), (width - 1 - x, y), (x, height - 1 - y), (width - 1 - x, height - 1 - y)] {
                let alpha = &mut image.get_pixel_mut(px, py).0[3];
                *alpha = (f32::from(*alpha) * coverage).round() as u8;
            }
        }
    }
}
