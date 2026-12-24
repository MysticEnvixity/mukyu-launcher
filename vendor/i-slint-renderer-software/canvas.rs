// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use super::draw_functions::{PremultipliedRgbaColor, TargetPixel};
use super::{PhysicalRegion, target_pixel_buffer};
use alloc::vec::Vec;
use core::ops::Range;
use i_slint_core::Color;
use i_slint_core::graphics::{GradientStop, ResolvedBrush, SharedImageBuffer, TexturePixelFormat};

const MASK: u32 = 0x00ff_00ff;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl IRect {
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }
    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
    pub fn intersect(&self, o: &IRect) -> IRect {
        IRect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1))
    }
    fn width(&self) -> usize {
        (self.x1 - self.x0) as usize
    }
    fn area(&self) -> usize {
        if self.is_empty() { 0 } else { self.width() * (self.y1 - self.y0) as usize }
    }
    fn contains(&self, o: &IRect) -> bool {
        self.x0 <= o.x0 && self.y0 <= o.y0 && self.x1 >= o.x1 && self.y1 >= o.y1
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl FRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x0: x, y0: y, x1: x + w, y1: y + h }
    }
    pub fn round_out(&self) -> IRect {
        const E: f32 = 1. / 256.;
        IRect::new(
            (self.x0 + E).floor() as i32,
            (self.y0 + E).floor() as i32,
            (self.x1 - E).ceil() as i32,
            (self.y1 - E).ceil() as i32,
        )
    }
    pub fn round(&self) -> IRect {
        let r = |v: f32| (v + 0.5).floor() as i32;
        IRect::new(r(self.x0), r(self.y0), r(self.x1), r(self.y1))
    }
    fn inset(&self, by: f32) -> Self {
        Self { x0: self.x0 + by, y0: self.y0 + by, x1: self.x1 - by, y1: self.y1 - by }
    }
    fn is_aligned(&self) -> bool {
        let near = |v: f32| (v - (v + 0.5).floor()).abs() < 1. / 128.;
        near(self.x0) && near(self.y0) && near(self.x1) && near(self.y1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Map {
    pub fn is_axis_aligned(&self) -> bool {
        self.b.abs() < 1e-5 && self.c.abs() < 1e-5 && self.a > 0. && self.d > 0.
    }
    pub fn is_translation(&self) -> bool {
        self.is_axis_aligned() && (self.a - 1.).abs() < 1e-5 && (self.d - 1.).abs() < 1e-5
    }
    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.tx, self.b * x + self.d * y + self.ty)
    }
    pub fn scale(&self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }
    pub fn inverse(&self) -> Option<Map> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-9 {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Map {
            a,
            b,
            c,
            d,
            tx: -(a * self.tx + c * self.ty),
            ty: -(b * self.tx + d * self.ty),
        })
    }
    pub fn rect(&self, r: &FRect) -> FRect {
        if self.is_axis_aligned() {
            return FRect {
                x0: r.x0 * self.a + self.tx,
                y0: r.y0 * self.d + self.ty,
                x1: r.x1 * self.a + self.tx,
                y1: r.y1 * self.d + self.ty,
            };
        }
        let p = [
            self.apply(r.x0, r.y0),
            self.apply(r.x1, r.y0),
            self.apply(r.x0, r.y1),
            self.apply(r.x1, r.y1),
        ];
        let mut out = FRect { x0: p[0].0, y0: p[0].1, x1: p[0].0, y1: p[0].1 };
        for (x, y) in p {
            out.x0 = out.x0.min(x);
            out.y0 = out.y0.min(y);
            out.x1 = out.x1.max(x);
            out.y1 = out.y1.max(y);
        }
        out
    }
}

#[inline(always)]
fn div255(v: u32) -> u32 {
    let v = v + 0x0080_0080;
    ((v + ((v >> 8) & MASK)) >> 8) & MASK
}

#[inline(always)]
fn div255_byte(v: u16) -> u8 {
    let v = v + 0x80;
    ((v + (v >> 8)) >> 8) as u8
}

#[inline(always)]
fn bytes(row: &[u32]) -> &[u8] {
    unsafe { core::slice::from_raw_parts(row.as_ptr().cast(), row.len() * 4) }
}

#[inline(always)]
fn bytes_mut(row: &mut [u32]) -> &mut [u8] {
    unsafe { core::slice::from_raw_parts_mut(row.as_mut_ptr().cast(), row.len() * 4) }
}

#[inline(always)]
pub fn scale(c: u32, a: u32) -> u32 {
    div255((c & MASK) * a) | (div255(((c >> 8) & MASK) * a) << 8)
}

#[inline(always)]
pub fn over(d: u32, s: u32) -> u32 {
    s + scale(d, 255 - (s >> 24))
}

#[inline(always)]
fn lerp(from: u32, to: u32, a: u32) -> u32 {
    let lane = |p: u32, q: u32| (p * 255).wrapping_add(q.wrapping_sub(p).wrapping_mul(a));
    div255(lane(from & MASK, to & MASK))
        | (div255(lane((from >> 8) & MASK, (to >> 8) & MASK)) << 8)
}

#[inline(always)]
fn mix256(p: u32, q: u32, f: u32) -> u32 {
    let lane = |p: u32, q: u32| (p << 8).wrapping_add(q.wrapping_sub(p).wrapping_mul(f));
    ((lane(p & MASK, q & MASK) >> 8) & MASK) | (lane((p >> 8) & MASK, (q >> 8) & MASK) & !MASK)
}

pub fn premultiply(c: Color) -> u32 {
    let a = c.alpha() as u32;
    let rgb = 0xff00_0000 | (c.red() as u32) << 16 | (c.green() as u32) << 8 | c.blue() as u32;
    scale(rgb, a)
}

macro_rules! vectorized {
    ($(fn $name:ident($($arg:ident: $ty:ty),*) $body:block)*) => {$(
        fn $name($($arg: $ty),*) {
            #[inline(always)]
            fn body($($arg: $ty),*) $body
            #[cfg(all(target_arch = "x86_64", feature = "std"))]
            {
                #[target_feature(enable = "avx2")]
                fn avx2($($arg: $ty),*) {
                    body($($arg),*)
                }
                if std::is_x86_feature_detected!("avx2") {
                    return unsafe { avx2($($arg),*) };
                }
            }
            body($($arg),*)
        }
    )*};
}

vectorized! {
    fn blend_solid_row(dst: &mut [u32], color: u32) {
        let inv = 255 - (color >> 24) as u16;
        let add: [u8; 32] = core::array::from_fn(|i| color.to_ne_bytes()[i % 4]);
        for block in bytes_mut(dst).chunks_mut(32) {
            for (d, c) in block.iter_mut().zip(&add) {
                *d = c + div255_byte(*d as u16 * inv);
            }
        }
    }
    fn lerp_row(dst: &mut [u32], saved: &[u32], alpha: u32) {
        let (a, b) = (alpha as u16, 255 - alpha as u16);
        for (d, s) in bytes_mut(dst).iter_mut().zip(bytes(saved)) {
            *d = div255_byte(*d as u16 * a + *s as u16 * b);
        }
    }
    fn mix_row(out: &mut [u32], top: &[u32], bottom: &[u32], f: u32) {
        let (f, g) = (f as u16, 256 - f as u16);
        for ((o, p), q) in bytes_mut(out).iter_mut().zip(bytes(top)).zip(bytes(bottom)) {
            *o = ((*p as u16 * g + *q as u16 * f) >> 8) as u8;
        }
    }
    fn over_row(dst: &mut [u32], src: &[u32]) {
        for (d, s) in dst.iter_mut().zip(src) {
            *d = over(*d, *s);
        }
    }
    fn over_row_alpha(dst: &mut [u32], src: &[u32], alpha: u32) {
        for (d, s) in dst.iter_mut().zip(src) {
            *d = over(*d, scale(*s, alpha));
        }
    }
    fn tint_row(row: &mut [u32], color: u32) {
        for p in row {
            *p = scale(color, *p >> 24);
        }
    }
    fn gradient_row(dst: &mut [u32], lut: &[u32; 256], start: f32, step: f32) {
        let mut index = [0u8; 64];
        for (block, line) in dst.chunks_mut(64).enumerate() {
            for (i, n) in index.iter_mut().enumerate() {
                let t = start + (block * 64 + i) as i32 as f32 * step;
                *n = unsafe { (t.clamp(0., 1.) * 255. + 0.5).to_int_unchecked::<i32>() } as u8;
            }
            for (d, n) in line.iter_mut().zip(&index) {
                *d = over(*d, lut[*n as usize]);
            }
        }
    }
    fn shape_row(dst: &mut [u32], x0: f32, fill: &ShapeRow, thin: f32, color: u32, ring: &ShapeRow, half: f32, ring_color: u32) {
        let ring_thin = (2. * half).min(1.);
        for (i, d) in dst.iter_mut().enumerate() {
            let x = x0 + i as i32 as f32;
            let base = scale(color, coverage(fill.distance(x), thin));
            let line = scale(ring_color, coverage(ring.distance(x).abs() - half, ring_thin));
            *d = over(*d, over(base, line));
        }
    }
    fn clip_row(dst: &mut [u32], saved: &[u32], x0: f32, shape: &ShapeRow) {
        for (i, (d, s)) in dst.iter_mut().zip(saved).enumerate() {
            *d = lerp(*s, *d, coverage(shape.distance(x0 + i as i32 as f32), 1.));
        }
    }
    fn unpack_rgb(out: &mut [u32], row: &[u8]) {
        let (out, rest) = out.split_at_mut(out.len().min(row.len().saturating_sub(1) / 3));
        for (i, o) in out.iter_mut().enumerate() {
            let p = unsafe { row.as_ptr().add(i * 3).cast::<u32>().read_unaligned() };
            *o = 0xff00_0000 | u32::from_be(p) >> 8;
        }
        for (o, p) in rest.iter_mut().zip(row[out.len() * 3..].chunks_exact(3)) {
            *o = 0xff00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
        }
    }
    fn unpack_rgba(out: &mut [u32], row: &[u8]) {
        for (o, p) in out.iter_mut().zip(row.chunks_exact(4)) {
            let p = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            *o = (p & 0xff00_ff00) | (p & 0xff) << 16 | (p >> 16 & 0xff);
        }
    }
    fn pick_row(out: &mut [u32], texels: &[u32], columns: &[(u32, u32)]) {
        let from = columns.first().map_or(0, |c| c.0);
        assert!(!texels.is_empty());
        let last = texels.len() - 1;
        for (o, &(x, f)) in out.iter_mut().zip(columns) {
            let x = ((x - from) as usize).min(last);
            let (p, q) = unsafe { (*texels.get_unchecked(x), *texels.get_unchecked((x + 1).min(last))) };
            *o = mix256(p, q, f);
        }
    }
    fn mask_row(dst: &mut [u32], mask: &[u8], color: u32) {
        for (d, m) in dst.iter_mut().zip(mask) {
            *d = over(*d, scale(color, *m as u32));
        }
    }
}

pub fn blend_solid(dst: &mut [u32], color: u32) {
    match color >> 24 {
        0 => {}
        255 => dst.fill(color),
        _ => blend_solid_row(dst, color),
    }
}

fn gradient_runs(dst: &mut [u32], lut: &[u32; 256], start: f32, step: f32) {
    let index = |i: usize| {
        let t = start + i as i32 as f32 * step;
        (t.clamp(0., 1.) * 255. + 0.5) as usize & 255
    };
    let mut from = 0;
    while from < dst.len() {
        let color = index(from);
        let next = color as f32 + if step > 0. { 0.5 } else { -0.5 };
        let guess = ((next / 255. - start) / step).clamp(0., dst.len() as f32) as usize;
        let mut to = guess.max(from + 1);
        while to > from + 1 && index(to - 1) != color {
            to -= 1;
        }
        while to < dst.len() && index(to) == color {
            to += 1;
        }
        blend_solid(&mut dst[from..to], lut[color]);
        from = to;
    }
}

#[derive(Copy, Clone)]
#[repr(transparent)]
pub struct Argb(pub u32);

impl TargetPixel for Argb {
    #[inline(always)]
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        self.0 = over(self.0, pack(c));
    }
    fn blend_slice(slice: &mut [Self], c: PremultipliedRgbaColor) {
        let len = slice.len();
        blend_solid(unsafe { core::slice::from_raw_parts_mut(slice.as_mut_ptr().cast(), len) }, pack(c));
    }
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self(0xff00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32)
    }
    fn background() -> Self {
        Self(0)
    }
}

pub fn pack(c: PremultipliedRgbaColor) -> u32 {
    (c.alpha as u32) << 24 | (c.red as u32) << 16 | (c.green as u32) << 8 | c.blue as u32
}

pub struct ArgbBuffer<'a> {
    pub data: &'a mut [u32],
    pub stride: usize,
}

impl<'a> ArgbBuffer<'a> {
    pub fn from_pixels<T: TargetPixel>(pixels: &'a mut [T], stride: usize) -> Option<Self> {
        if size_of::<T>() != 4 || align_of::<T>() != 4 {
            return None;
        }
        let bits = |p: T| unsafe { core::mem::transmute_copy::<T, u32>(&p) };
        if bits(T::from_rgb(1, 2, 3)) != 0xff01_0203 || bits(T::background()) != 0 {
            return None;
        }
        let len = pixels.len();
        let data = unsafe { core::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast(), len) };
        Some(Self { data, stride })
    }
}

impl target_pixel_buffer::TargetPixelBuffer for ArgbBuffer<'_> {
    type TargetPixel = Argb;
    fn line_slice(&mut self, line: usize) -> &mut [Argb] {
        let line = &mut self.data[line * self.stride..][..self.stride];
        let len = line.len();
        unsafe { core::slice::from_raw_parts_mut(line.as_mut_ptr().cast(), len) }
    }
    fn num_lines(&self) -> usize {
        self.data.len() / self.stride
    }
    fn argb(&mut self) -> Option<(&mut [u32], usize)> {
        Some((&mut *self.data, self.stride))
    }
}

pub fn disjoint_rects(region: &PhysicalRegion) -> Vec<IRect> {
    let mut out = Vec::new();
    let mut ranges = Vec::new();
    let mut line = region.bounding_rect().origin.y;
    while let Some(next) = super::region_line_ranges(region, line, &mut ranges) {
        for r in &ranges {
            let (x0, x1, y0) = (r.start as i32, r.end as i32, line as i32);
            let above = out.iter_mut().find(|o: &&mut IRect| o.y1 == y0 && o.x0 == x0 && o.x1 == x1);
            match above {
                Some(above) => above.y1 = next as i32,
                None => out.push(IRect::new(x0, y0, x1, next as i32)),
            }
        }
        line = next;
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: FRect,
    pub radius: [f32; 4],
}

impl Shape {
    pub fn new(rect: FRect, radius: [f32; 4]) -> Self {
        let limit = ((rect.x1 - rect.x0).min(rect.y1 - rect.y0) / 2.).max(0.);
        Self { rect, radius: radius.map(|r| r.clamp(0., limit)) }
    }
    fn grow(&self, by: f32) -> Self {
        Self::new(self.rect.inset(-by), self.radius.map(|r| if r > 0. { r + by } else { 0. }))
    }
    #[inline(always)]
    fn distance(&self, x: f32, y: f32) -> f32 {
        let r = &self.rect;
        let (dx, dy) = (x - (r.x0 + r.x1) * 0.5, y - (r.y0 + r.y1) * 0.5);
        let radius = self.radius[match (dx < 0., dy < 0.) {
            (true, true) => 0,
            (false, true) => 1,
            (false, false) => 2,
            (true, false) => 3,
        }];
        let qx = dx.abs() - (r.x1 - r.x0) * 0.5 + radius;
        let qy = dy.abs() - (r.y1 - r.y0) * 0.5 + radius;
        let outside = if qx > 0. && qy > 0. { (qx * qx + qy * qy).sqrt() } else { qx.max(qy) };
        outside - radius
    }
    fn row(&self, y: f32) -> ShapeRow {
        let r = &self.rect;
        let dy = y - (r.y0 + r.y1) * 0.5;
        let [tl, tr, br, bl] = self.radius;
        let (left, right) = if dy < 0. { (tl, tr) } else { (bl, br) };
        let qy = dy.abs() - (r.y1 - r.y0) * 0.5;
        ShapeRow {
            middle: (r.x0 + r.x1) * 0.5,
            half_width: (r.x1 - r.x0) * 0.5,
            left: (left, qy + left),
            right: (right, qy + right),
        }
    }
    fn is_straight_at(&self, y: f32) -> bool {
        let [tl, tr, br, bl] = self.radius;
        y > self.rect.y0 + tl.max(tr) + 2. && y < self.rect.y1 - bl.max(br) - 2.
    }
    fn thinness(&self) -> f32 {
        (self.rect.x1 - self.rect.x0).min(self.rect.y1 - self.rect.y0).clamp(0., 1.)
    }
    fn edge(&self, y: f32) -> (f32, f32) {
        let [tl, tr, br, bl] = self.radius;
        if y < self.rect.y0 + tl.max(tr) + 1. {
            (tl, tr)
        } else if y > self.rect.y1 - bl.max(br) - 1. {
            (bl, br)
        } else {
            (0., 0.)
        }
    }
}

#[derive(Clone, Copy)]
struct ShapeRow {
    middle: f32,
    half_width: f32,
    left: (f32, f32),
    right: (f32, f32),
}

impl ShapeRow {
    #[inline(always)]
    fn distance(&self, x: f32) -> f32 {
        let dx = x - self.middle;
        let (radius, qy) = if dx < 0. { self.left } else { self.right };
        let qx = dx.abs() - self.half_width + radius;
        let far = (qx * qx + qy * qy).sqrt();
        let near = if qx > qy { qx } else { qy };
        (if (qx > 0.) & (qy > 0.) { far } else { near }) - radius
    }
}

#[inline(always)]
fn coverage(distance: f32, thin: f32) -> u32 {
    let c = 0.5 - distance;
    let c = if c > 0. { c } else { 0. };
    let c = if c < 1. { c } else { 1. };
    unsafe { (c * thin * 255. + 0.5).to_int_unchecked::<i32>() as u32 }
}

#[derive(PartialEq)]
pub enum Paint {
    Solid(u32),
    Linear { lut: Vec<u32>, x: f32, y: f32, c: f32 },
    Radial { lut: Vec<u32>, inverse: Map, cx: f32, cy: f32, scale: f32 },
    Conic { lut: Vec<u32>, inverse: Map, cx: f32, cy: f32 },
}

fn lookup_table(stops: &[GradientStop], alpha: f32) -> Vec<u32> {
    let rgba = |s: &GradientStop| {
        [s.color.alpha() as f32 * alpha, s.color.red() as f32, s.color.green() as f32, s.color.blue() as f32]
    };
    (0..256)
        .map(|i| {
            let t = i as f32 / 255.;
            let next = stops.iter().position(|s| s.position >= t).unwrap_or(stops.len());
            let c = match (next.checked_sub(1).map(|p| &stops[p]), stops.get(next)) {
                (Some(p), Some(n)) => {
                    let f = (t - p.position) / (n.position - p.position).max(1e-6);
                    let (p, n) = (rgba(p), rgba(n));
                    let a = p[0] + (n[0] - p[0]) * f;
                    let mut out = [a; 4];
                    for k in 1..4 {
                        let (x, y) = (p[k] * p[0], n[k] * n[0]);
                        out[k] = if a > 0. { (x + (y - x) * f) / a } else { 0. };
                    }
                    out
                }
                (Some(s), None) | (None, Some(s)) => rgba(s),
                (None, None) => [0.; 4],
            };
            let [a, r, g, b] = c.map(|v| (v + 0.5).clamp(0., 255.) as u8);
            premultiply(Color::from_argb_u8(a, r, g, b))
        })
        .collect()
}

impl Paint {
    pub fn new(brush: Option<ResolvedBrush>, alpha: f32, map: &Map) -> Paint {
        let Some(brush) = brush else { return Paint::Solid(0) };
        if let ResolvedBrush::SolidColor(c) = &brush {
            let a = (c.alpha() as f32 * alpha + 0.5) as u8;
            return Paint::Solid(premultiply(Color::from_argb_u8(a, c.red(), c.green(), c.blue())));
        }
        let Some(inverse) = map.inverse() else { return Paint::Solid(0) };
        match brush {
            ResolvedBrush::LinearGradient(g) => {
                let (dx, dy) = (g.end.x - g.start.x, g.end.y - g.start.y);
                let len = (dx * dx + dy * dy).max(1e-6);
                let (dx, dy) = (dx / len, dy / len);
                Paint::Linear {
                    lut: lookup_table(&g.stops, alpha),
                    x: dx * inverse.a + dy * inverse.b,
                    y: dx * inverse.c + dy * inverse.d,
                    c: dx * (inverse.tx - g.start.x) + dy * (inverse.ty - g.start.y),
                }
            }
            ResolvedBrush::RadialGradient(g) => Paint::Radial {
                lut: lookup_table(&g.stops, alpha),
                inverse,
                cx: g.center.x,
                cy: g.center.y,
                scale: 1. / g.radius.get().max(1e-6),
            },
            ResolvedBrush::ConicGradient(g) => Paint::Conic {
                lut: lookup_table(&g.stops, alpha),
                inverse,
                cx: g.center.x,
                cy: g.center.y,
            },
            ResolvedBrush::SolidColor(_) => Paint::Solid(0),
        }
    }
    fn fade(&mut self, alpha: u32) {
        match self {
            Paint::Solid(c) => *c = scale(*c, alpha),
            Paint::Linear { lut, .. } | Paint::Radial { lut, .. } | Paint::Conic { lut, .. } => {
                lut.iter_mut().for_each(|c| *c = scale(*c, alpha))
            }
        }
    }
    fn is_opaque(&self) -> bool {
        match self {
            Paint::Solid(c) => c >> 24 == 255,
            Paint::Linear { lut, .. } | Paint::Radial { lut, .. } | Paint::Conic { lut, .. } => {
                lut.iter().all(|c| c >> 24 == 255)
            }
        }
    }
    pub fn is_transparent(&self) -> bool {
        matches!(self, Paint::Solid(c) if c >> 24 == 0)
    }
    fn row_color(&self, y: f32) -> Option<u32> {
        match self {
            Paint::Solid(c) => Some(*c),
            Paint::Linear { x, .. } if x.abs() < 1e-7 => Some(self.at(0., y)),
            _ => None,
        }
    }
    #[inline(always)]
    fn at(&self, px: f32, py: f32) -> u32 {
        let index = |t: f32| (t.clamp(0., 1.) * 255. + 0.5) as usize & 255;
        match self {
            Paint::Solid(c) => *c,
            Paint::Linear { lut, x, y, c } => lut[index(px * x + py * y + c)],
            Paint::Radial { lut, inverse, cx, cy, scale } => {
                let (x, y) = inverse.apply(px, py);
                lut[index(((x - cx).powi(2) + (y - cy).powi(2)).sqrt() * scale)]
            }
            Paint::Conic { lut, inverse, cx, cy } => {
                let (x, y) = inverse.apply(px, py);
                let turn = (x - cx).atan2(cy - y) / core::f32::consts::TAU;
                lut[index(turn - turn.floor())]
            }
        }
    }
}

struct Texture<'a> {
    pub data: &'a [u8],
    pub format: TexturePixelFormat,
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

impl Texture<'_> {
    #[inline(always)]
    fn fetch(&self, x: usize, y: usize) -> u32 {
        let bpp = self.format.bpp();
        let p = &self.data[y * self.stride + x * bpp..][..bpp];
        let rgb = |p: &[u8]| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
        match self.format {
            TexturePixelFormat::Rgb => 0xff00_0000 | rgb(p),
            TexturePixelFormat::Rgba => match p[3] {
                255 => 0xff00_0000 | rgb(p),
                0 => 0,
                a => scale(0xff00_0000 | rgb(p), a as u32),
            },
            TexturePixelFormat::RgbaPremultiplied => (p[3] as u32) << 24 | rgb(p),
            _ => (p[0] as u32) * 0x0101_0101,
        }
    }
    fn sample_row(&self, y: usize, columns: &[(u32, u32)], texels: &mut Vec<u32>, out: &mut Vec<u32>) {
        let (Some(first), Some(last)) = (columns.first(), columns.last()) else { return out.clear() };
        let (from, to) = (first.0 as usize, (last.0 as usize + 2).min(self.width));
        let bpp = self.format.bpp();
        let row = &self.data[y * self.stride + from * bpp..y * self.stride + to * bpp];
        texels.resize(to - from, 0);
        match self.format {
            TexturePixelFormat::Rgb => unpack_rgb(texels, row),
            TexturePixelFormat::RgbaPremultiplied => unpack_rgba(texels, row),
            _ => texels.iter_mut().enumerate().for_each(|(i, t)| *t = self.fetch(from + i, y)),
        }
        out.resize(columns.len(), 0);
        pick_row(out, texels, columns);
    }
    #[inline(always)]
    fn sample(&self, u: f32, v: f32) -> u32 {
        let (u, v) = (u.clamp(0., (self.width - 1) as f32), v.clamp(0., (self.height - 1) as f32));
        let (x, y) = (u as usize, v as usize);
        let (fx, fy) = (((u - x as f32) * 256.) as u32, ((v - y as f32) * 256.) as u32);
        let (nx, ny) = ((x + 1).min(self.width - 1), (y + 1).min(self.height - 1));
        let top = mix256(self.fetch(x, y), self.fetch(nx, y), fx);
        let bottom = mix256(self.fetch(x, ny), self.fetch(nx, ny), fx);
        mix256(top, bottom, fy)
    }
}

#[derive(Clone)]
enum LayerKind {
    Opacity(u32),
    Rounded(Shape),
}

#[derive(Clone)]
struct Layer {
    kind: LayerKind,
    rects: Vec<IRect>,
    start: usize,
}

#[derive(Clone, Default)]
struct Layers {
    open: Vec<Layer>,
    saved: Vec<u32>,
}

#[derive(Default)]
struct Scratch {
    layers: Layers,
    columns: Vec<(u32, u32)>,
    texels: Vec<u32>,
    rows: [Vec<u32>; 2],
    row: Vec<u32>,
    layered: bool,
}

pub enum Pixels {
    Image(SharedImageBuffer, usize),
    Mask(usize),
}

impl PartialEq for Pixels {
    fn eq(&self, other: &Self) -> bool {
        let place = |b: &SharedImageBuffer| match b {
            SharedImageBuffer::RGB8(b) => (0, b.as_bytes().as_ptr(), b.width(), b.height()),
            SharedImageBuffer::RGBA8(b) => (1, b.as_bytes().as_ptr(), b.width(), b.height()),
            SharedImageBuffer::RGBA8Premultiplied(b) => {
                (2, b.as_bytes().as_ptr(), b.width(), b.height())
            }
        };
        match (self, other) {
            (Pixels::Image(a, i), Pixels::Image(b, j)) => i == j && place(a) == place(b),
            (Pixels::Mask(i), Pixels::Mask(j)) => i == j,
            _ => false,
        }
    }
}

#[derive(PartialEq)]
pub struct TextureSource {
    pub pixels: Pixels,
    pub format: TexturePixelFormat,
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

#[derive(PartialEq)]
enum Command {
    Clear(u32),
    Rect(IRect, Paint),
    Shape(Map, Shape, Paint, Option<(Shape, f32, Paint)>),
    Mask { x: i32, y: i32, start: usize, stride: usize, size: (i32, i32), color: u32 },
    Texture { map: Map, dst: FRect, source: TextureSource, alpha: u32, tint: Option<u32> },
    Opacity(f32),
    Rounded(Shape, Vec<IRect>),
    End,
}

#[derive(PartialEq)]
struct Step {
    command: Command,
    clip: IRect,
    bounds: IRect,
    solid: IRect,
    parent: usize,
}

const NO_PARENT: usize = usize::MAX;

struct Tile {
    rect: IRect,
    offset: usize,
    layers: Layers,
}

#[derive(Default)]
struct KeptTile {
    count: usize,
    layers: Layers,
}

enum Start {
    Fresh,
    Store(usize, usize),
    Reuse(usize),
}

#[derive(Default)]
struct Backdrop {
    steps: Vec<Step>,
    masks: Vec<u8>,
    rects: Vec<IRect>,
    pixels: Vec<u32>,
    tiles: Vec<KeptTile>,
}

#[derive(Default)]
pub struct Recording {
    backdrop: Backdrop,
    flushed: bool,
    steps: Vec<Step>,
    masks: Vec<u8>,
    rects: Vec<IRect>,
    tiles: Vec<Tile>,
    workers: Vec<Scratch>,
    open: Vec<(usize, bool, IRect)>,
}

const TILE_PIXELS: i32 = 1 << 16;
const PIXELS_PER_THREAD: usize = 1 << 15;
const SMALLEST_BACKDROP: usize = 1 << 17;

impl Step {
    fn touches(&self, tile: &IRect) -> bool {
        !self.bounds.intersect(tile).is_empty()
    }

    fn mask<'a>(&self, masks: &'a [u8]) -> &'a [u8] {
        match &self.command {
            Command::Mask { start, stride, size, .. } => &masks[*start..start + stride * size.1 as usize],
            Command::Texture { source: TextureSource { pixels: Pixels::Mask(start), stride, height, .. }, .. } => {
                &masks[*start..start + stride * height]
            }
            _ => &[],
        }
    }
}

impl Backdrop {
    fn plan(&self, kept: usize, steps: &[Step], masks: &[u8], tile: &IRect) -> Start {
        let mut old = self.steps.iter().filter(|s| s.touches(tile));
        let new = steps.iter().enumerate().filter(|(_, s)| s.touches(tile));
        let (mut fading, mut cost, mut count) = (0, 0, 0);
        let mut open = Vec::new();
        let mut reuse = None;
        let mut best = (0, 0, 0);
        let mut changed = false;
        for (i, step) in new {
            let same = old.next().is_some_and(|before| {
                before == step && before.mask(&self.masks) == step.mask(masks)
            });
            if !same {
                changed = true;
                break;
            }
            count += 1;
            match step.command {
                Command::Opacity(_) => {
                    open.push(1);
                    fading += 1;
                }
                Command::Rounded(..) => open.push(0),
                Command::End => {
                    fading -= open.pop().unwrap_or(0);
                    cost += step.bounds.intersect(tile).area();
                }
                _ => cost += step.bounds.intersect(tile).area(),
            }
            if fading == 0 {
                best = (i + 1, count, cost);
                if count == kept {
                    reuse = Some((i + 1, cost));
                }
            }
        }
        match reuse {
            Some((from, done)) if !changed || best.2 - done < 2 * tile.area() => Start::Reuse(from),
            _ if !changed => Start::Fresh,
            _ if best.2 >= 3 * tile.area() => Start::Store(best.0, best.1),
            _ => Start::Fresh,
        }
    }
}

impl Recording {
    pub fn start_frame(&mut self, rects: Vec<IRect>) {
        self.finish_frame();
        self.flushed = false;
        for r in &rects {
            let height = (TILE_PIXELS / (r.x1 - r.x0).max(1)).clamp(16, 128);
            let mut y0 = r.y0;
            while y0 < r.y1 {
                let y1 = ((y0.div_euclid(height) + 1) * height).min(r.y1);
                self.tiles.push(Tile { rect: IRect::new(r.x0, y0, r.x1, y1), offset: 0, layers: Layers::default() });
                y0 = y1;
            }
        }
        self.rects = rects;
    }

    pub fn finish_frame(&mut self) {
        self.steps.clear();
        self.masks.clear();
        self.tiles.clear();
        self.open.clear();
        for w in &mut self.workers {
            w.layers.open.clear();
            w.layers.saved.clear();
            if !core::mem::take(&mut w.layered) {
                w.layers.saved = Vec::new();
            }
        }
    }

    pub fn holds_backdrop(&self) -> bool {
        !self.backdrop.steps.is_empty()
    }

    pub fn forget_backdrop(&mut self) {
        self.backdrop = Backdrop::default();
    }

    fn prepare_backdrop(&mut self, area: usize) -> bool {
        let first = !core::mem::replace(&mut self.flushed, true);
        let kept = &mut self.backdrop;
        if !first || !self.open.is_empty() || area < SMALLEST_BACKDROP || kept.rects != self.rects {
            kept.tiles = Vec::new();
            kept.pixels = Vec::new();
            return false;
        }
        if kept.pixels.len() != area {
            kept.pixels = alloc::vec![0; area];
            kept.tiles.clear();
        }
        kept.tiles.resize_with(self.tiles.len(), KeptTile::default);
        true
    }

    fn visible(&self, bounds: &IRect) -> bool {
        self.rects.iter().any(|r| !r.intersect(bounds).is_empty())
    }

    fn push(&mut self, command: Command, clip: IRect, bounds: IRect, solid: IRect) {
        let bounds = bounds.intersect(&clip);
        if self.visible(&bounds) {
            let fading = self.open.iter().any(|(_, fades, _)| *fades);
            let solid = if fading { IRect::default() } else { solid.intersect(&clip) };
            let parent = self.parent();
            self.steps.push(Step { command, clip, bounds, solid, parent });
        }
    }

    pub fn clear(&mut self, color: u32) {
        let all = IRect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        self.push(Command::Clear(color), all, all, all);
    }

    pub fn fill_rect(&mut self, rect: &IRect, clip: &IRect, paint: Paint) {
        let solid = if paint.is_opaque() { *rect } else { IRect::default() };
        self.push(Command::Rect(*rect, paint), *clip, *rect, solid);
    }

    pub fn fill_shape(
        &mut self,
        map: &Map,
        clip: &IRect,
        fill: &Shape,
        fill_paint: Paint,
        ring: Option<(Shape, f32, Paint)>,
    ) {
        let outer = ring.as_ref().map_or(fill.rect, |(s, w, _)| {
            let o = s.grow(w * 0.5).rect;
            FRect {
                x0: o.x0.min(fill.rect.x0),
                y0: o.y0.min(fill.rect.y0),
                x1: o.x1.max(fill.rect.x1),
                y1: o.y1.max(fill.rect.y1),
            }
        });
        let bounds = map.rect(&outer).inset(-1.).round_out();
        let mut solid = IRect::default();
        if fill_paint.is_opaque() && map.is_axis_aligned() {
            let k = map.scale();
            let [tl, tr, br, bl] = fill.radius;
            let r = map.rect(&fill.rect);
            let edge = if r.is_aligned() { 0. } else { 1. };
            let inner = |r: f32| if r > 0. { r * k + 1. } else { edge };
            solid = IRect::new(
                (r.x0 + edge).round() as i32,
                (r.y0 + inner(tl.max(tr))).ceil() as i32,
                (r.x1 - edge).round() as i32,
                (r.y1 - inner(bl.max(br))).floor() as i32,
            );
        }
        self.push(Command::Shape(*map, *fill, fill_paint, ring), *clip, bounds, solid);
    }

    pub fn draw_mask(&mut self, x: i32, y: i32, mask: &[u8], stride: usize, size: (i32, i32), clip: &IRect, color: u32) {
        let bounds = IRect::new(x, y, x + size.0, y + size.1);
        if color != 0 && self.visible(&bounds.intersect(clip)) {
            let start = self.store_mask(mask);
            let command = Command::Mask { x, y, start, stride, size, color };
            self.push(command, *clip, bounds, IRect::default());
        }
    }

    pub fn store_mask(&mut self, mask: &[u8]) -> usize {
        let start = self.masks.len();
        self.masks.extend_from_slice(mask);
        start
    }

    pub fn draw_texture(
        &mut self,
        map: &Map,
        clip: &IRect,
        dst: &FRect,
        source: TextureSource,
        alpha: u32,
        tint: Option<u32>,
    ) {
        if source.width == 0 || source.height == 0 || dst.x1 <= dst.x0 || dst.y1 <= dst.y0 || alpha == 0 {
            return;
        }
        let bounds = map.rect(dst).inset(-1.).round_out();
        let command = Command::Texture { map: *map, dst: *dst, source, alpha, tint };
        self.push(command, *clip, bounds, IRect::default());
    }

    fn parent(&self) -> usize {
        self.open.last().map_or(NO_PARENT, |(step, _, _)| *step)
    }

    fn begin(&mut self, command: Command, clip: &IRect) {
        let fades = matches!(command, Command::Opacity(_));
        let (solid, parent) = (IRect::default(), self.parent());
        self.steps.push(Step { command, clip: *clip, bounds: *clip, solid, parent });
        self.open.push((self.steps.len() - 1, fades, *clip));
    }

    pub fn begin_opacity(&mut self, bounds: &IRect, opacity: f32) {
        self.begin(Command::Opacity(opacity), bounds);
    }

    pub fn begin_rounded_clip(&mut self, shape: Shape, clip: &IRect) {
        self.begin(Command::Rounded(shape, corner_rects(&shape, clip)), clip);
    }

    fn fold_fade(&mut self) -> bool {
        let [.., Step { command: Command::Opacity(opacity), clip, .. }, last] = &mut self.steps[..] else {
            return false;
        };
        let alpha = (*opacity * 255. + 0.5) as u32;
        match &mut last.command {
            Command::Rect(_, paint) | Command::Shape(_, _, paint, None) => paint.fade(alpha),
            Command::Mask { color, .. } => *color = scale(*color, alpha),
            Command::Texture { alpha: a, .. } => *a = scale(*a, alpha),
            _ => return false,
        }
        last.clip = last.clip.intersect(clip);
        last.bounds = last.bounds.intersect(clip);
        last.solid = IRect::default();
        let last = self.steps.pop();
        self.steps.pop();
        let parent = self.parent();
        self.steps.extend(last.map(|step| Step { parent, ..step }));
        true
    }

    pub fn end_layer(&mut self) {
        let empty = matches!(
            self.steps.last(),
            Some(Step { command: Command::Opacity(_) | Command::Rounded(..), .. })
        );
        let bounds = self.open.pop().map_or(IRect::default(), |(_, _, clip)| clip);
        if empty {
            self.steps.pop();
        } else if !self.fold_fade() {
            let (none, parent) = (IRect::default(), self.parent());
            self.steps.push(Step { command: Command::End, clip: none, bounds, solid: none, parent });
        }
    }

    pub fn replay(&mut self, data: &mut [u32], stride: usize) {
        if self.steps.is_empty() {
            return;
        }
        struct Shared<T>(*mut T);
        unsafe impl<T> Sync for Shared<T> {}
        impl<T> Shared<T> {
            fn at(&self, i: usize) -> *mut T {
                unsafe { self.0.add(i) }
            }
        }
        let area: usize = self.tiles.iter().map(|t| t.rect.area()).sum();
        let keep = self.prepare_backdrop(area);
        let mut offset = 0;
        for t in &mut self.tiles {
            t.offset = offset;
            offset += t.rect.area();
        }
        let backdrop = Shared(self.backdrop.pixels.as_mut_ptr());
        let kept_tiles = Shared(self.backdrop.tiles.as_mut_ptr());
        let before = &self.backdrop;
        let threads =
            super::workers::available().min(self.tiles.len()).min(area / PIXELS_PER_THREAD).max(1);
        if self.workers.len() < threads {
            self.workers.resize_with(threads, Scratch::default);
        }
        let count = self.tiles.len();
        let tiles = Shared(self.tiles.as_mut_ptr());
        let workers = Shared(self.workers.as_mut_ptr());
        let pixels = Shared(data.as_mut_ptr());
        let len = data.len();
        let next = core::sync::atomic::AtomicUsize::new(0);
        let (steps, masks) = (&self.steps[..], &self.masks[..]);
        super::workers::run(threads, &|worker| {
            let scratch = unsafe { &mut *workers.at(worker) };
            loop {
                let i = next.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                if i >= count {
                    break;
                }
                let tile = unsafe { &mut *tiles.at(i) };
                let resumed = !tile.layers.open.is_empty();
                if resumed {
                    core::mem::swap(&mut tile.layers, &mut scratch.layers);
                }
                let mut canvas =
                    Canvas { data: pixels.at(0), len, stride, tile: tile.rect, scratch: &mut *scratch };
                let mut from = 0;
                if keep {
                    let kept = unsafe { &mut *kept_tiles.at(i) };
                    let pixels = unsafe {
                        core::slice::from_raw_parts_mut(backdrop.at(tile.offset), tile.rect.area())
                    };
                    match before.plan(kept.count, steps, masks, &tile.rect) {
                        Start::Fresh => kept.count = 0,
                        Start::Store(end, count) => {
                            canvas.run(steps, 0..end, masks);
                            canvas.copy(pixels, |line, kept| kept.copy_from_slice(line));
                            kept.layers.clone_from(&canvas.scratch.layers);
                            kept.count = count;
                            from = end;
                        }
                        Start::Reuse(end) => {
                            if needed_steps(steps, end..steps.len(), &tile.rect, &mut Vec::new()) {
                                canvas.copy(pixels, |line, kept| line.copy_from_slice(kept));
                            }
                            canvas.scratch.layers.clone_from(&kept.layers);
                            from = end;
                        }
                    }
                }
                canvas.run(steps, from..steps.len(), masks);
                if resumed || !scratch.layers.open.is_empty() {
                    core::mem::swap(&mut tile.layers, &mut scratch.layers);
                }
            }
        });
        if area >= SMALLEST_BACKDROP && self.open.is_empty() {
            core::mem::swap(&mut self.backdrop.steps, &mut self.steps);
            core::mem::swap(&mut self.backdrop.masks, &mut self.masks);
            self.backdrop.rects.clone_from(&self.rects);
        } else if self.holds_backdrop() {
            self.forget_backdrop();
        }
        self.steps.clear();
        self.masks.clear();
        self.open.iter_mut().for_each(|(step, _, _)| *step = NO_PARENT);
    }
}

fn needed_steps(steps: &[Step], range: Range<usize>, tile: &IRect, out: &mut Vec<Range<usize>>) -> bool {
    let start = range.start;
    let Some(cover) = steps[range.clone()].iter().rposition(|s| s.solid.contains(tile)) else {
        out.push(range);
        return true;
    };
    let cover = start + cover;
    let mut layers = Vec::new();
    let mut parent = steps[cover].parent;
    let mut from_start = false;
    while parent != NO_PARENT && parent >= start {
        layers.push(parent);
        if let Command::Rounded(_, corners) = &steps[parent].command
            && corners.iter().any(|c| !c.intersect(tile).is_empty())
        {
            from_start = needed_steps(steps, start..parent, tile, out);
            break;
        }
        parent = steps[parent].parent;
    }
    out.extend(layers.into_iter().rev().map(|i| i..i + 1));
    out.push(cover..range.end);
    from_start
}

fn corner_rects(shape: &Shape, clip: &IRect) -> Vec<IRect> {
    let o = shape.rect.round_out();
    let [tl, tr, br, bl] = shape.radius.map(|r| r.ceil() as i32 + 1);
    let limit = |a: i32, b: i32, size: i32| if a + b > size { (size / 2, size - size / 2) } else { (a, b) };
    let (w, h) = (o.x1 - o.x0, o.y1 - o.y0);
    let (top, bottom) = limit(tl.max(tr), bl.max(br), h);
    let (left, right) = limit(tl.max(bl), tr.max(br), w);
    let mut rects = Vec::with_capacity(8);
    let (y1, y2, x1, x2) = (o.y0 + top, o.y1 - bottom, o.x0 + left, o.x1 - right);
    rects.push(IRect::new(o.x0, o.y0, x1, y1));
    rects.push(IRect::new(x2, o.y0, o.x1, y1));
    rects.push(IRect::new(o.x0, y2, x1, o.y1));
    rects.push(IRect::new(x2, y2, o.x1, o.y1));
    if !shape.rect.is_aligned() {
        rects.push(IRect::new(x1, o.y0, x2, (o.y0 + 1).min(y1)));
        rects.push(IRect::new(x1, (o.y1 - 1).max(y2), x2, o.y1));
        rects.push(IRect::new(o.x0, y1, (o.x0 + 1).min(x1), y2));
        rects.push(IRect::new((o.x1 - 1).max(x2), y1, o.x1, y2));
    }
    for r in &mut rects {
        *r = r.intersect(clip);
    }
    rects.retain(|r| !r.is_empty());
    rects
}

struct Canvas<'a> {
    data: *mut u32,
    len: usize,
    stride: usize,
    tile: IRect,
    scratch: &'a mut Scratch,
}

impl Canvas<'_> {
    fn run(&mut self, steps: &[Step], range: Range<usize>, masks: &[u8]) {
        let mut needed = Vec::new();
        needed_steps(steps, range, &self.tile, &mut needed);
        for step in needed.into_iter().flat_map(|r| &steps[r]) {
            if !step.touches(&self.tile) {
                continue;
            }
            let clip = &step.clip;
            match &step.command {
                Command::Opacity(opacity) => self.begin_opacity(clip, *opacity),
                Command::Rounded(shape, corners) => self.push_layer(LayerKind::Rounded(*shape), corners),
                Command::End => self.end_layer(),
                Command::Clear(color) => {
                    let all = self.tile;
                    self.each_line(&all, |_, _, line| line.fill(*color));
                }
                Command::Rect(rect, paint) => self.fill_rect(rect, clip, paint),
                Command::Shape(map, fill, paint, ring) => {
                    let ring = ring.as_ref().map(|(s, w, p)| (s, *w, p));
                    self.fill_shape(map, clip, fill, paint, ring);
                }
                Command::Mask { x, y, start, stride, size, color } => {
                    self.draw_mask(*x, *y, &masks[*start..], *stride, *size, clip, *color)
                }
                Command::Texture { map, dst, source, alpha, tint } => {
                    let data = match &source.pixels {
                        Pixels::Mask(start) => &masks[*start..],
                        Pixels::Image(SharedImageBuffer::RGB8(b), start) => &b.as_bytes()[*start..],
                        Pixels::Image(SharedImageBuffer::RGBA8(b), start) => &b.as_bytes()[*start..],
                        Pixels::Image(SharedImageBuffer::RGBA8Premultiplied(b), start) => {
                            &b.as_bytes()[*start..]
                        }
                    };
                    let texture = Texture {
                        data,
                        format: source.format,
                        stride: source.stride,
                        width: source.width,
                        height: source.height,
                    };
                    self.draw_texture(map, clip, dst, &texture, *alpha, *tint);
                }
            }
        }
    }

    fn copy(&mut self, kept: &mut [u32], f: impl Fn(&mut [u32], &mut [u32])) {
        let all = self.tile;
        let mut rows = kept.chunks_exact_mut(all.width());
        self.each_line(&all, |_, _, line| f(line, rows.next().unwrap()));
    }

    #[inline(always)]
    fn line(&self, y: i32, r: &IRect) -> *mut [u32] {
        let start = y as usize * self.stride + r.x0 as usize;
        assert!(y >= 0 && r.x0 >= 0 && start + r.width() <= self.len);
        core::ptr::slice_from_raw_parts_mut(unsafe { self.data.add(start) }, r.width())
    }

    fn each_line(&mut self, clip: &IRect, mut f: impl FnMut(i32, i32, &mut [u32])) {
        let r = self.tile.intersect(clip);
        if r.is_empty() {
            return;
        }
        for y in r.y0..r.y1 {
            f(r.x0, y, unsafe { &mut *self.line(y, &r) });
        }
    }

    fn fill_rect(&mut self, rect: &IRect, clip: &IRect, paint: &Paint) {
        self.each_line(&rect.intersect(clip), |x0, y, line| {
            let cy = y as f32 + 0.5;
            if let Some(c) = paint.row_color(cy) {
                return blend_solid(line, c);
            }
            if let Paint::Linear { lut, x, y, c } = paint
                && let Ok(lut) = lut[..].try_into()
            {
                let start = (x0 as f32 + 0.5) * x + cy * y + c;
                if x.abs() * 255. < 1. / 12. {
                    return gradient_runs(line, lut, start, *x);
                }
                return gradient_row(line, lut, start, *x);
            }
            for (i, d) in line.iter_mut().enumerate() {
                *d = over(*d, paint.at((x0 + i as i32) as f32 + 0.5, cy));
            }
        });
    }

    fn fill_shape(
        &mut self,
        map: &Map,
        clip: &IRect,
        fill: &Shape,
        fill_paint: &Paint,
        ring: Option<(&Shape, f32, &Paint)>,
    ) {
        if !map.is_axis_aligned() {
            return self.fill_shape_rotated(map, clip, fill, fill_paint, ring);
        }
        let k = map.scale();
        let place = |s: &Shape| Shape::new(map.rect(&s.rect), s.radius.map(|r| r * k));
        let fill = place(fill);
        let ring = ring.map(|(s, w, p)| (place(s), w * k * 0.5, p));
        if ring.is_none() && fill.radius == [0.; 4] && fill.rect.is_aligned() {
            return self.fill_rect(&fill.rect.round(), clip, fill_paint);
        }
        let outer = match &ring {
            Some((s, half, _)) => {
                let o = s.rect.inset(-half);
                FRect {
                    x0: o.x0.min(fill.rect.x0),
                    y0: o.y0.min(fill.rect.y0),
                    x1: o.x1.max(fill.rect.x1),
                    y1: o.y1.max(fill.rect.y1),
                }
            }
            None => fill.rect,
        };
        let thin = fill.thinness();
        let ring_edge = ring.as_ref().map_or(0., |(_, half, _)| 2. * half);
        let bounds = outer.round_out().intersect(clip);
        const SIDE: usize = 16;
        let mut sides: Option<([u32; SIDE], u32, [u32; SIDE])> = None;
        let solid = matches!(fill_paint, Paint::Solid(_))
            && ring.as_ref().is_none_or(|(_, _, p)| matches!(p, Paint::Solid(_)));
        self.each_line(&bounds, |x0, y, line| {
            let cy = y as f32 + 0.5;
            let margin = ring.as_ref().map_or(0., |(_, half, _)| half + 1.);
            let straight = solid
                && [cy - margin, cy + margin].iter().all(|y| {
                    fill.is_straight_at(*y) && ring.as_ref().is_none_or(|(s, _, _)| s.is_straight_at(*y))
                });
            let base = fill_paint.row_color(cy);
            let ring_base = ring.as_ref().and_then(|(_, _, p)| p.row_color(cy));
            let color = |cx: f32| {
                let c = base.unwrap_or_else(|| fill_paint.at(cx, cy));
                let mut s = scale(c, coverage(fill.distance(cx, cy), thin));
                if let Some((shape, half, paint)) = &ring {
                    let c = ring_base.unwrap_or_else(|| paint.at(cx, cy));
                    let near = shape.distance(cx, cy).abs() - half;
                    s = over(s, scale(c, coverage(near, (2. * half).min(1.))));
                }
                s
            };
            let (mut left, mut right) = fill.edge(cy);
            if let Some((shape, half, _)) = &ring {
                let (l, r) = shape.edge(cy);
                left = left.max(if l > 0. { l + half } else { 0. });
                right = right.max(if r > 0. { r + half } else { 0. });
            }
            let len = line.len() as i32;
            let a = ((outer.x0 + left.max(ring_edge) + 1.).ceil() as i32 - x0).clamp(0, len);
            let b = ((outer.x1 - right.max(ring_edge) - 1.).floor() as i32 - x0).clamp(a, len);
            let (a, b) = (a as usize, b as usize);
            let end = len as usize - b;
            if straight && a <= SIDE && end <= SIDE && a < b {
                let (left, middle, right) = sides.get_or_insert_with(|| {
                    let at = |i: usize| color((x0 + i as i32) as f32 + 0.5);
                    let left = core::array::from_fn(|i| if i < a { at(i) } else { 0 });
                    let right = core::array::from_fn(|i| if i < end { at(b + i) } else { 0 });
                    (left, at(a), right)
                });
                for (d, s) in line[..a].iter_mut().zip(left.iter()) {
                    *d = over(*d, *s);
                }
                blend_solid(&mut line[a..b], *middle);
                for (d, s) in line[b..].iter_mut().zip(right.iter()) {
                    *d = over(*d, *s);
                }
                return;
            }
            let flat = base.is_some() && (ring.is_none() || ring_base.is_some());
            let mut edge = |from: usize, to: usize| {
                if from >= to {
                    return;
                }
                if let (Some(base), true) = (base, flat) {
                    let row = fill.row(cy);
                    let (ring_row, half, ring_color) = match &ring {
                        Some((s, half, _)) => (s.row(cy), *half, ring_base.unwrap_or(0)),
                        None => (row, 0., 0),
                    };
                    let x = (x0 + from as i32) as f32 + 0.5;
                    return shape_row(&mut line[from..to], x, &row, thin, base, &ring_row, half, ring_color);
                }
                for i in from..to {
                    let s = color((x0 + i as i32) as f32 + 0.5);
                    if s != 0 {
                        line[i] = over(line[i], s);
                    }
                }
            };
            edge(0, a);
            edge(b, len as usize);
            if a < b {
                if flat {
                    blend_solid(&mut line[a..b], color((x0 + a as i32) as f32 + 0.5));
                } else {
                    edge(a, b);
                }
            }
        });
    }

    fn fill_shape_rotated(
        &mut self,
        map: &Map,
        clip: &IRect,
        fill: &Shape,
        fill_paint: &Paint,
        ring: Option<(&Shape, f32, &Paint)>,
    ) {
        let Some(inverse) = map.inverse() else { return };
        let k = map.scale();
        let outer = ring.as_ref().map_or(fill.rect, |(s, w, _)| s.grow(w * 0.5).rect);
        let bounds = map.rect(&outer).inset(-1.).round_out().intersect(clip);
        self.each_line(&bounds, |x0, y, line| {
            for (i, d) in line.iter_mut().enumerate() {
                let (cx, cy) = ((x0 + i as i32) as f32 + 0.5, y as f32 + 0.5);
                let (x, y) = inverse.apply(cx, cy);
                let mut s = scale(fill_paint.at(cx, cy), coverage(fill.distance(x, y) * k, 1.));
                if let Some((shape, w, paint)) = &ring {
                    let near = (shape.distance(x, y).abs() - w * 0.5) * k;
                    s = over(s, scale(paint.at(cx, cy), coverage(near, 1.)));
                }
                if s != 0 {
                    *d = over(*d, s);
                }
            }
        });
    }

    fn draw_mask(&mut self, x: i32, y: i32, mask: &[u8], stride: usize, size: (i32, i32), clip: &IRect, color: u32) {
        let bounds = IRect::new(x, y, x + size.0, y + size.1).intersect(clip);
        self.each_line(&bounds, |x0, ly, line| {
            let row = &mask[(ly - y) as usize * stride + (x0 - x) as usize..][..line.len()];
            if line.len() >= 24 {
                return mask_row(line, row, color);
            }
            for (d, m) in line.iter_mut().zip(row) {
                if *m != 0 {
                    *d = over(*d, scale(color, *m as u32));
                }
            }
        });
    }

    fn draw_texture(
        &mut self,
        map: &Map,
        clip: &IRect,
        dst: &FRect,
        tex: &Texture,
        alpha: u32,
        tint: Option<u32>,
    ) {
        if tex.width == 0 || tex.height == 0 || dst.x1 <= dst.x0 || dst.y1 <= dst.y0 || alpha == 0 {
            return;
        }
        if !map.is_axis_aligned() {
            return self.draw_texture_rotated(map, clip, dst, tex, alpha, tint);
        }
        let mut target = map.rect(dst);
        let bounds = target.round_out();
        let translation = map.is_translation();
        if translation {
            let (dx, dy) = (
                (target.x0 + 0.5).floor() - target.x0,
                (target.y0 + 0.5).floor() - target.y0,
            );
            target = FRect {
                x0: target.x0 + dx,
                y0: target.y0 + dy,
                x1: target.x1 + dx,
                y1: target.y1 + dy,
            };
        }
        let (tw, th) = (target.x1 - target.x0, target.y1 - target.y0);
        let exact = translation
            && (tw - tex.width as f32).abs() < 0.02
            && (th - tex.height as f32).abs() < 0.02;
        let opaque = tex.format == TexturePixelFormat::Rgb && tint.is_none();
        let (step_x, step_y) = (tex.width as f32 / tw, tex.height as f32 / th);
        let bounds = bounds.intersect(&target.round_out()).intersect(clip);
        let mut scratch_rows = core::mem::take(&mut self.scratch.rows);
        let mut row = core::mem::take(&mut self.scratch.row);
        let mut columns = core::mem::take(&mut self.scratch.columns);
        let mut texels = core::mem::take(&mut self.scratch.texels);
        let edge = |lo: f32, hi: f32, p: i32| {
            ((hi.min((p + 1) as f32) - lo.max(p as f32)).clamp(0., 1.) * 255. + 0.5) as u32
        };
        let r = bounds.intersect(&self.tile);
        if !r.is_empty() {
            columns.clear();
            columns.extend((r.x0..r.x1).map(|x| {
                if exact {
                    return (((x - target.x0 as i32).max(0) as u32).min(tex.width as u32 - 1), 0);
                }
                let u = ((x as f32 + 0.5 - target.x0) * step_x - 0.5).clamp(0., (tex.width - 1) as f32);
                (u as u32, ((u - u.floor()) * 256.) as u32)
            }));
            let left = edge(target.x0, target.x1, r.x0);
            let right = edge(target.x0, target.x1, r.x1 - 1);
            let mut tags = [usize::MAX; 2];
            for y in r.y0..r.y1 {
                let v = if exact {
                    ((y - target.y0 as i32).max(0) as f32).min((tex.height - 1) as f32)
                } else {
                    ((y as f32 + 0.5 - target.y0) * step_y - 0.5).clamp(0., (tex.height - 1) as f32)
                };
                let (top, f) = (v as usize, ((v - v.floor()) * 256.) as u32);
                let bottom = (top + 1).min(tex.height - 1);
                if tags[0] != top {
                    if tags[1] == top {
                        scratch_rows.swap(0, 1);
                        tags.swap(0, 1);
                    } else {
                        tex.sample_row(top, &columns, &mut texels, &mut scratch_rows[0]);
                        tags[0] = top;
                    }
                }
                let single = f == 0 || bottom == top;
                let line = unsafe { &mut *self.line(y, &r) };
                let a = scale(edge(target.y0, target.y1, y), alpha);
                let last = line.len() - 1;
                let ends = (line[0], line[last]);
                let direct = a == 255 && opaque && !single;
                if direct {
                    if tags[1] != bottom {
                        tex.sample_row(bottom, &columns, &mut texels, &mut scratch_rows[1]);
                        tags[1] = bottom;
                    }
                    mix_row(line, &scratch_rows[0], &scratch_rows[1], f);
                } else if !single {
                    if tags[1] != bottom {
                        tex.sample_row(bottom, &columns, &mut texels, &mut scratch_rows[1]);
                        tags[1] = bottom;
                    }
                    row.resize(columns.len(), 0);
                    mix_row(&mut row, &scratch_rows[0], &scratch_rows[1], f);
                }
                if let Some(color) = tint {
                    if single {
                        row.clear();
                        row.extend_from_slice(&scratch_rows[0]);
                    }
                    tint_row(&mut row, color);
                }
                let source: &[u32] = if single && tint.is_none() { &scratch_rows[0] } else { &row };
                if direct {
                } else if a == 255 && opaque {
                    line.copy_from_slice(source);
                } else if a == 255 {
                    over_row(line, source);
                } else {
                    over_row_alpha(line, source, a);
                }
                if left < 255 {
                    line[0] = lerp(ends.0, line[0], left);
                }
                if right < 255 && last > 0 {
                    line[last] = lerp(ends.1, line[last], right);
                }
            }
        }
        self.scratch.rows = scratch_rows;
        self.scratch.row = row;
        self.scratch.columns = columns;
        self.scratch.texels = texels;
    }

    fn draw_texture_rotated(&mut self, map: &Map, clip: &IRect, dst: &FRect, tex: &Texture, alpha: u32, tint: Option<u32>) {
        let Some(inverse) = map.inverse() else { return };
        let k = map.scale();
        let shape = Shape::new(*dst, [0.; 4]);
        let step_x = tex.width as f32 / (dst.x1 - dst.x0);
        let step_y = tex.height as f32 / (dst.y1 - dst.y0);
        let bounds = map.rect(dst).inset(-1.).round_out().intersect(clip);
        self.each_line(&bounds, |x0, y, line| {
            for (i, d) in line.iter_mut().enumerate() {
                let (x, y) = inverse.apply((x0 + i as i32) as f32 + 0.5, y as f32 + 0.5);
                let c = coverage(shape.distance(x, y) * k, 1.);
                if c == 0 {
                    continue;
                }
                let mut s = tex.sample((x - dst.x0) * step_x - 0.5, (y - dst.y0) * step_y - 0.5);
                if let Some(color) = tint {
                    s = scale(color, s >> 24);
                }
                *d = over(*d, scale(s, scale(c, alpha)));
            }
        });
    }

    fn push_layer(&mut self, kind: LayerKind, bounds: &[IRect]) {
        let rects: Vec<IRect> =
            bounds.iter().map(|b| b.intersect(&self.tile)).filter(|r| !r.is_empty()).collect();
        let start = self.scratch.layers.saved.len();
        for r in &rects {
            for y in r.y0..r.y1 {
                let line = unsafe { &*self.line(y, r) };
                self.scratch.layers.saved.extend_from_slice(line);
            }
            self.scratch.layered = true;
        }
        self.scratch.layers.open.push(Layer { kind, rects, start });
    }

    fn begin_opacity(&mut self, bounds: &IRect, opacity: f32) {
        self.push_layer(LayerKind::Opacity((opacity * 255. + 0.5) as u32), &[*bounds]);
    }

    fn end_layer(&mut self) {
        let Some(layer) = self.scratch.layers.open.pop() else { return };
        let mut at = layer.start;
        for r in &layer.rects {
            for y in r.y0..r.y1 {
                let saved = &self.scratch.layers.saved[at..at + r.width()];
                at += r.width();
                let line = unsafe { &mut *self.line(y, r) };
                match &layer.kind {
                    LayerKind::Opacity(a) => lerp_row(line, saved, *a),
                    LayerKind::Rounded(shape) => {
                        clip_row(line, saved, r.x0 as f32 + 0.5, &shape.row(y as f32 + 0.5))
                    }
                }
            }
        }
        self.scratch.layers.saved.truncate(layer.start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas_test(size: usize, back: u32, f: impl FnOnce(&mut Canvas)) -> Vec<u32> {
        let mut data = alloc::vec![back; size * size];
        let mut scratch = Scratch::default();
        let tile = IRect::new(0, 0, size as i32, size as i32);
        let len = data.len();
        f(&mut Canvas { data: data.as_mut_ptr(), len, stride: size, tile, scratch: &mut scratch });
        data
    }

    const ONE: Map = Map { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. };

    #[test]
    fn math_is_exact_at_the_ends() {
        for c in [0u32, 0xff12_3456, 0xffff_ffff, 0xff80_0001] {
            assert_eq!(scale(c, 255), c);
            assert_eq!(scale(c, 0), 0);
            assert_eq!(over(0xff65_4321, c), if c == 0 { 0xff65_4321 } else { c });
            for a in 0..=255 {
                assert_eq!(lerp(c, c, a), c);
            }
            for f in 0..=256 {
                assert_eq!(mix256(c, c, f), c);
            }
        }
        assert_eq!(mix256(0xff00_0000, 0xffff_ffff, 128), 0xff7f_7f7f);
        for i in 0..20_000u32 {
            let (p, q) = (i.wrapping_mul(2_654_435_761), i.wrapping_mul(40_503).rotate_left(13));
            let f = i % 257;
            let a = i % 256;
            for k in [0, 8, 16, 24] {
                let (x, y) = (p >> k & 255, q >> k & 255);
                assert_eq!(mix256(p, q, f) >> k & 255, (x * (256 - f) + y * f) >> 8);
                let exact = (x * (255 - a) + y * a) as f32 / 255.;
                assert!((lerp(p, q, a) >> k & 255) as f32 - exact <= 0.51);
            }
        }
    }

    #[test]
    fn fast_gradients_match_the_exact_ones() {
        let lut: Vec<u32> = (0..256u32).map(|i| premultiply(Color::from_argb_u8(255, i as u8, 255 - i as u8, 9))).collect();
        for (x, y, c) in [(0.004, 0.001, 0.), (-0.009, 0.002, 1.1), (0.0003, 0.007, -0.2), (-0.0002, 0.004, 0.3), (1e-6, 0.004, 0.)] {
            let paint = Paint::Linear { lut: lut.clone(), x, y, c };
            let data = canvas_test(200, 0xff00_0000, |canvas| {
                let all = IRect::new(0, 0, 200, 200);
                canvas.fill_rect(&all, &all, &paint);
            });
            for (i, p) in data.iter().enumerate() {
                let q = paint.at((i % 200) as f32 + 0.5, (i / 200) as f32 + 0.5);
                for k in [0, 8, 16, 24] {
                    assert!((p >> k & 255).abs_diff(q >> k & 255) <= 1);
                }
            }
        }
    }

    #[test]
    fn translucent_fill_keeps_the_target_opaque() {
        for a in 0..=255u8 {
            let c = premultiply(Color::from_argb_u8(a, 200, 100, 50));
            assert_eq!(over(0xff20_4060, c) >> 24, 255);
        }
    }

    #[test]
    fn rounded_shapes_are_symmetric_and_solid_inside() {
        let clip = IRect::new(0, 0, 40, 40);
        let shape = Shape::new(FRect::new(2., 2., 36., 36.), [10.; 4]);
        let out = canvas_test(40, 0xff00_0000, |c| {
            c.fill_shape(&ONE, &clip, &shape, &Paint::Solid(0xffff_ffff), None)
        });
        for y in 0..40 {
            for x in 0..40 {
                assert_eq!(out[y * 40 + x], out[y * 40 + 39 - x]);
                assert_eq!(out[y * 40 + x], out[(39 - y) * 40 + x]);
            }
        }
        assert_eq!(out[20 * 40 + 20], 0xffff_ffff);
        assert_eq!(out[2 * 40 + 2], 0xff00_0000);
        assert_eq!(out[2 * 40 + 20], 0xffff_ffff);
    }

    #[test]
    fn a_wide_border_is_drawn_at_its_real_width() {
        let clip = IRect::new(0, 0, 40, 40);
        let ring = Shape::new(FRect::new(2.75, 2.75, 34.5, 34.5), [9.; 4]);
        let out = canvas_test(40, 0xff00_0000, |c| {
            let fill = Shape::new(FRect::new(2., 2., 36., 36.), [10.; 4]);
            c.fill_shape(&ONE, &clip, &fill, &Paint::Solid(0), Some((&ring, 1.5, &Paint::Solid(0xffff_ffff))))
        });
        let row: u32 = (0..20).map(|x| out[20 * 40 + x] & 255).sum();
        assert!((row as f32 / 255. - 1.5).abs() < 0.02, "{row}");
    }

    #[test]
    fn textures_copy_exactly_at_their_own_size() {
        let data: Vec<u8> = (0..16 * 16 * 3).map(|v| (v * 7 % 251) as u8).collect();
        let tex = Texture { data: &data, format: TexturePixelFormat::Rgb, stride: 48, width: 16, height: 16 };
        let clip = IRect::new(0, 0, 20, 20);
        let out = canvas_test(20, 0, |c| {
            c.draw_texture(&Map { tx: 1.8, ty: 2.2, ..ONE }, &clip, &FRect::new(0., 0., 16., 16.), &tex, 255, None)
        });
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(out[(y + 2) * 20 + x + 2], tex.fetch(x, y));
            }
        }
        assert_eq!(out[2 * 20 + 1], 0);
    }

    #[test]
    fn scaled_textures_stay_flat_and_inside_their_edges() {
        let data = alloc::vec![200u8; 10 * 10 * 3];
        let tex = Texture { data: &data, format: TexturePixelFormat::Rgb, stride: 30, width: 10, height: 10 };
        for (k, angle) in [(0.5f32, 0f32), (1.37, 0.), (3., 0.), (1.37, 0.6)] {
            let (s, c) = angle.sin_cos();
            let map = Map { a: k * c, b: k * s, c: -k * s, d: k * c, tx: 20.3 - 5. * k * (c - s), ty: 20.6 - 5. * k * (s + c) };
            let out = canvas_test(40, 0xff00_0000, |cv| {
                cv.draw_texture(&map, &IRect::new(0, 0, 40, 40), &FRect::new(0., 0., 10., 10.), &tex, 255, None)
            });
            assert_eq!(out[20 * 40 + 20], 0xffc8_c8c8);
            let area: f32 = out.iter().map(|p| (p & 255) as f32 / 200.).sum();
            assert!((area - (10. * k) * (10. * k)).abs() < 0.03 * area + 1., "{k} {angle} {area}");
        }
    }

    #[test]
    fn layers_fade_a_group_as_one_picture() {
        let clip = IRect::new(0, 0, 8, 8);
        let out = canvas_test(8, 0xff00_0000, |c| {
            c.begin_opacity(&clip, 0.5);
            c.fill_rect(&clip, &clip, &Paint::Solid(0xff00_00ff));
            c.fill_rect(&clip, &clip, &Paint::Solid(0xffff_ffff));
            c.end_layer();
        });
        assert!(out.iter().all(|p| *p == 0xff80_8080));
    }

    #[test]
    fn rounded_clip_matches_a_rounded_fill() {
        let clip = IRect::new(0, 0, 40, 40);
        for off in [0., 0.4] {
            let shape = Shape::new(FRect::new(2. + off, 3., 33., 31.), [12., 4., 9., 0.]);
            let clipped = canvas_test(40, 0xff10_2030, |c| {
                c.push_layer(LayerKind::Rounded(shape), &corner_rects(&shape, &clip));
                c.fill_rect(&shape.rect.round_out(), &clip, &Paint::Solid(0xffff_ffff));
                c.end_layer();
            });
            let filled = canvas_test(40, 0xff10_2030, |c| {
                c.fill_shape(&ONE, &clip, &shape, &Paint::Solid(0xffff_ffff), None)
            });
            for (a, b) in clipped.iter().zip(&filled) {
                assert!(((a & 255) as i32 - (b & 255) as i32).abs() <= 1);
            }
        }
    }

    #[test]
    fn tiles_and_threads_give_the_same_picture_as_one_pass() {
        let (w, h) = (700, 500);
        let screen = IRect::new(0, 0, w, h);
        let texels: Vec<u8> = (0..90 * 70 * 3).map(|v| (v * 31 % 253) as u8).collect();
        let mask: Vec<u8> = (0..60 * 40).map(|v| (v * 13 % 256) as u8).collect();
        let mut seed = 7u32;
        let mut random = |limit: i32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) % limit as u32) as i32
        };
        for round in 0..60 {
            let mut recording = Recording::default();
            recording.start_frame(alloc::vec![screen]);
            recording.clear(0xff20_1820);
            let mut open = 0;
            for _ in 0..60 {
                let (x, y) = (random(w) as f32 - 40.5, random(h) as f32 - 30.);
                let (sw, sh) = ((random(w) + 4) as f32 * 1.3, (random(h) + 4) as f32 * 1.1);
                let alpha = if random(2) == 0 { 255 } else { random(256) as u8 };
                let color = premultiply(Color::from_argb_u8(alpha, random(256) as u8, 90, 200));
                let rect = FRect::new(x, y, sw, sh);
                match random(8) {
                    0 => recording.fill_rect(&rect.round(), &screen, Paint::Solid(color)),
                    1 | 2 => {
                        let shape = Shape::new(rect, [random(30) as f32; 4]);
                        let ring = (random(2) == 0).then(|| (shape, 1.5, Paint::Solid(color)));
                        recording.fill_shape(&ONE, &screen, &shape, Paint::Solid(color), ring)
                    }
                    3 => recording.draw_mask(x as i32, y as i32, &mask, 60, (60, 40), &screen, color),
                    4 | 5 => {
                        let turn = if random(3) == 0 { 0.3f32 } else { 0. };
                        let (s, c) = turn.sin_cos();
                        let map = Map { a: c, b: s, c: -s, d: c, tx: x, ty: y };
                        let pixels = i_slint_core::graphics::SharedPixelBuffer::clone_from_slice(&texels, 90, 70);
                        let source = TextureSource {
                            pixels: Pixels::Image(SharedImageBuffer::RGB8(pixels), 0),
                            format: TexturePixelFormat::Rgb,
                            stride: 270,
                            width: 90,
                            height: 70,
                        };
                        recording.draw_texture(&map, &screen, &FRect::new(0., 0., sw, sh), source, alpha as u32, None)
                    }
                    6 if random(2) == 0 => {
                        recording.begin_opacity(&rect.round_out().intersect(&screen), 0.6);
                        open += 1;
                    }
                    6 => {
                        recording.begin_rounded_clip(Shape::new(rect, [20.; 4]), &rect.round_out().intersect(&screen));
                        open += 1;
                    }
                    _ if open > 0 => {
                        recording.end_layer();
                        open -= 1;
                    }
                    _ => {}
                }
            }
            for _ in 0..open {
                recording.end_layer();
            }
            let mut whole = alloc::vec![0u32; (w * h) as usize];
            let mut scratch = Scratch::default();
            let len = whole.len();
            let mut canvas = Canvas { data: whole.as_mut_ptr(), len, stride: w as usize, tile: screen, scratch: &mut scratch };
            let solids: Vec<IRect> = recording.steps.iter().map(|s| s.solid).collect();
            recording.steps.iter_mut().for_each(|s| s.solid = IRect::default());
            canvas.run(&recording.steps, 0..recording.steps.len(), &recording.masks);
            recording.steps.iter_mut().zip(solids).for_each(|(s, solid)| s.solid = solid);
            let mut tiled = alloc::vec![0u32; (w * h) as usize];
            recording.replay(&mut tiled, w as usize);
            for (i, (a, b)) in whole.iter().zip(&tiled).enumerate() {
                assert_eq!(a, b, "round {round} at {} {}", i as i32 % w, i as i32 / w);
            }
        }
    }

    #[test]
    fn a_kept_backdrop_never_changes_the_picture() {
        let (w, h) = (640, 480);
        let screen = IRect::new(0, 0, w, h);
        let mut kept = Recording::default();
        let mut reused = 0;
        for frame in 0..40 {
            let record = |r: &mut Recording| {
                r.start_frame(alloc::vec![screen]);
                r.clear(0xff10_1010);
                r.begin_rounded_clip(Shape::new(FRect::new(0., 0., 640., 480.), [22.; 4]), &screen);
                for i in 0..30 {
                    let shift = if (20..23).contains(&frame) && i == 25 { frame } else { 0 };
                    let rect = IRect::new(i * 9 + shift, i * 5, 400 + i * 7, 300 + i * 5);
                    r.fill_rect(&rect, &screen, Paint::Solid(premultiply(Color::from_argb_u8(120, i as u8 * 8, 99, 50))));
                    let text = [(i * 5 + if frame > 30 { 9 } else { 0 }) as u8; 100];
                    r.draw_mask(i * 11, 200, &text, 10, (10, 10), &screen, 0xffff_ffff);
                }
                r.begin_opacity(&screen, frame as f32 / 40.);
                r.fill_rect(&IRect::new(50, 50, 500, 400), &screen, Paint::Solid(0xff00_4080));
                r.end_layer();
                if frame % 9 == 4 {
                    r.fill_rect(&IRect::new(0, 100, 640, 330), &screen, Paint::Solid(0xff90_4080));
                }
                r.end_layer();
            };
            let mut a = alloc::vec![0u32; (w * h) as usize];
            record(&mut kept);
            reused += kept.backdrop.tiles.iter().any(|t| t.count > 0) as usize;
            kept.replay(&mut a, w as usize);
            kept.finish_frame();
            let mut fresh = Recording::default();
            let mut b = alloc::vec![0u32; (w * h) as usize];
            record(&mut fresh);
            fresh.replay(&mut b, w as usize);
            assert!(a == b, "frame {frame}");
        }
        assert!(reused > 25, "{reused}");
    }

    #[test]
    fn fading_one_shape_equals_fading_its_layer() {
        let screen = IRect::new(0, 0, 60, 60);
        let shape = Shape::new(FRect::new(5., 6., 40., 44.), [9.; 4]);
        for fade in [0.1, 0.5, 0.93] {
            let draw = |extra: bool| {
                let mut r = Recording::default();
                r.start_frame(alloc::vec![screen]);
                r.clear(0xff30_6090);
                r.begin_opacity(&screen, fade);
                r.fill_shape(&ONE, &screen, &shape, Paint::Solid(0xc090_3000), None);
                if extra {
                    r.fill_rect(&screen, &screen, Paint::Solid(0));
                }
                r.end_layer();
                assert_eq!(r.steps.len(), if extra { 5 } else { 2 });
                let mut data = alloc::vec![0u32; 3600];
                r.replay(&mut data, 60);
                data
            };
            for (a, b) in draw(false).iter().zip(&draw(true)) {
                for k in [0, 8, 16, 24] {
                    assert!((a >> k & 255).abs_diff(b >> k & 255) <= 2, "{fade} {a:x} {b:x}");
                }
            }
        }
    }
}
