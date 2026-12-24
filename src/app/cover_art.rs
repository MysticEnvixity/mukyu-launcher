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

pub fn shrink_to_scale(image: RgbaImage, logical_width: u32, logical_height: u32, scale: f32) -> RgbaImage {
    let pixels = |logical: u32| ((logical as f32 * scale).ceil() as u32).max(1);
    let (width, height) = (pixels(logical_width), pixels(logical_height));
    if width >= image.width() || height >= image.height() {
        return image;
    }
    let (step_x, step_y) = (image.width() as f32 / width as f32, image.height() as f32 / height as f32);
    let (last_x, last_y) = ((image.width() - 1) as f32, (image.height() - 1) as f32);
    RgbaImage::from_fn(width, height, |x, y| {
        let u = ((x as f32 + 0.5) * step_x - 0.5).clamp(0.0, last_x);
        let v = ((y as f32 + 0.5) * step_y - 0.5).clamp(0.0, last_y);
        image::imageops::interpolate_bilinear(&image, u, v).unwrap_or(image::Rgba([0, 0, 0, 0]))
    })
}
