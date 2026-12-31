//! Deterministic vector path tessellation engine and 4× supersampled CPU AA rasterizer.
//! - Adaptive De Casteljau subdivision for quadratic and cubic Bézier curves with a hard depth cap.
//! - Convex fill (centroid triangle fan) and bevel-safe stroke expansion into GPU `QuadVertex`
//!   single-draw-call batches using the atlas solid white texel UV.
//! - Deterministic 2×2 supersampled CPU rasterizer with even-odd fills, segment-distance strokes,
//!   and Porter-Duff source-over alpha blending.

use crate::atlas::GlyphAtlas;
use crate::canvas::QuadVertex;
use nex_ui_ir::Color;

/// Maximum recursive De Casteljau subdivision depth per Bézier curve segment.
pub const MAX_BEZIER_DEPTH: usize = 10;

const MIN_TOLERANCE: f32 = 0.05;
const RASTER_FLATNESS_TOLERANCE: f32 = 0.25;
const CIRCLE_KAPPA: f32 = 0.552_284_8;
const EPS_SQ: f32 = 1e-10;
const SUBPIXEL_OFFSETS: [[f32; 2]; 4] = [[0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]];

/// Individual vector path command.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathVerb {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    QuadTo(f32, f32, f32, f32),
    CubicTo(f32, f32, f32, f32, f32, f32),
    Close,
}

/// Sequence of vector path verbs supporting lines, quadratic/cubic Béziers, and closed shapes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VectorPath {
    verbs: Vec<PathVerb>,
}

impl VectorPath {
    pub fn new() -> Self {
        Self { verbs: Vec::new() }
    }

    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.verbs.push(PathVerb::MoveTo(x, y));
        self
    }

    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.verbs.push(PathVerb::LineTo(x, y));
        self
    }

    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) -> &mut Self {
        self.verbs.push(PathVerb::QuadTo(cx, cy, x, y));
        self
    }

    pub fn cubic_to(
        &mut self,
        c1x: f32,
        c1y: f32,
        c2x: f32,
        c2y: f32,
        x: f32,
        y: f32,
    ) -> &mut Self {
        self.verbs.push(PathVerb::CubicTo(c1x, c1y, c2x, c2y, x, y));
        self
    }

    pub fn close(&mut self) -> &mut Self {
        self.verbs.push(PathVerb::Close);
        self
    }

    pub fn verbs(&self) -> &[PathVerb] {
        &self.verbs
    }

    /// Builds a rounded rectangle path with `r` clamped to `[0, min(w, h) * 0.5]` using 4 quadratic corner arcs.
    pub fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Self {
        let mut path = Self::new();
        if !x.is_finite()
            || !y.is_finite()
            || !w.is_finite()
            || !h.is_finite()
            || w <= 0.0
            || h <= 0.0
        {
            return path;
        }
        let max_r = w.min(h) * 0.5;
        let radius = if r.is_finite() {
            r.clamp(0.0, max_r)
        } else {
            0.0
        };
        path.move_to(x + radius, y);
        path.line_to(x + w - radius, y);
        path.quad_to(x + w, y, x + w, y + radius);
        path.line_to(x + w, y + h - radius);
        path.quad_to(x + w, y + h, x + w - radius, y + h);
        path.line_to(x + radius, y + h);
        path.quad_to(x, y + h, x, y + h - radius);
        path.line_to(x, y + radius);
        path.quad_to(x, y, x + radius, y);
        path.close();
        path
    }

    /// Builds a circle path using the 4-segment cubic Bézier approximation (`k = 0.552_284_8 * r`).
    pub fn circle(cx: f32, cy: f32, r: f32) -> Self {
        let mut path = Self::new();
        if !cx.is_finite() || !cy.is_finite() || !r.is_finite() || r <= 0.0 {
            return path;
        }
        let k = CIRCLE_KAPPA * r;
        path.move_to(cx + r, cy);
        path.cubic_to(cx + r, cy + k, cx + k, cy + r, cx, cy + r);
        path.cubic_to(cx - k, cy + r, cx - r, cy + k, cx - r, cy);
        path.cubic_to(cx - r, cy - k, cx - k, cy - r, cx, cy - r);
        path.cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
        path.close();
        path
    }
}

/// Flattens a `VectorPath` into subpaths of 2D polyline vertices using adaptive De Casteljau subdivision.
/// Non-positive or non-finite tolerances are clamped to `0.05`, and recursion depth is capped at `MAX_BEZIER_DEPTH`.
pub fn flatten_path(path: &VectorPath, tolerance: f32) -> Vec<Vec<[f32; 2]>> {
    let tol = if tolerance.is_finite() && tolerance > 0.0 {
        tolerance
    } else {
        MIN_TOLERANCE
    };
    let mut out = Vec::new();
    let mut active: Vec<[f32; 2]> = Vec::new();
    let mut current = [0.0_f32, 0.0_f32];
    let mut subpath_start = [0.0_f32, 0.0_f32];

    for &verb in &path.verbs {
        match verb {
            PathVerb::MoveTo(x, y) => {
                if !active.is_empty() {
                    out.push(std::mem::take(&mut active));
                }
                if x.is_finite() && y.is_finite() {
                    let p = [x, y];
                    current = p;
                    subpath_start = p;
                    active.push(p);
                }
            }
            PathVerb::LineTo(x, y) => {
                if x.is_finite() && y.is_finite() {
                    let p = [x, y];
                    if active.is_empty() {
                        subpath_start = current;
                        active.push(current);
                    }
                    active.push(p);
                    current = p;
                }
            }
            PathVerb::QuadTo(cx, cy, x, y) => {
                if cx.is_finite() && cy.is_finite() && x.is_finite() && y.is_finite() {
                    if active.is_empty() {
                        subpath_start = current;
                        active.push(current);
                    }
                    let end = [x, y];
                    flatten_quad(current, [cx, cy], end, tol, 0, &mut active);
                    current = end;
                }
            }
            PathVerb::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                if c1x.is_finite()
                    && c1y.is_finite()
                    && c2x.is_finite()
                    && c2y.is_finite()
                    && x.is_finite()
                    && y.is_finite()
                {
                    if active.is_empty() {
                        subpath_start = current;
                        active.push(current);
                    }
                    let end = [x, y];
                    flatten_cubic(current, [c1x, c1y], [c2x, c2y], end, tol, 0, &mut active);
                    current = end;
                }
            }
            PathVerb::Close => {
                if !active.is_empty() {
                    if active
                        .last()
                        .is_some_and(|&last| dist_sq(last, subpath_start) > EPS_SQ)
                    {
                        active.push(subpath_start);
                    }
                    out.push(std::mem::take(&mut active));
                    current = subpath_start;
                }
            }
        }
    }

    if !active.is_empty() {
        out.push(active);
    }
    out
}

/// Tessellates convex subpaths of `path` as centroid triangle fans in NDC `[-1.0, 1.0]`
/// sampling the atlas solid white texel.
pub fn tessellate_fill_convex(
    path: &VectorPath,
    color: Color,
    viewport_w: f32,
    viewport_h: f32,
    tolerance: f32,
) -> Vec<QuadVertex> {
    let vw = safe_viewport_dim(viewport_w);
    let vh = safe_viewport_dim(viewport_h);
    let uv = GlyphAtlas::solid_uv();
    let col = color_to_rgba_f32(color);
    let subpaths = flatten_path(path, tolerance);
    let mut verts = Vec::new();

    for pts in subpaths {
        let mut n = pts.len();
        if n >= 2
            && pts
                .first()
                .zip(pts.last())
                .is_some_and(|(&a, &b)| dist_sq(a, b) <= EPS_SQ)
        {
            n -= 1;
        }
        if n < 3 {
            continue;
        }
        let ring = &pts[..n];
        let mut cx = 0.0_f32;
        let mut cy = 0.0_f32;
        for p in ring {
            cx += p[0];
            cy += p[1];
        }
        let inv_n = 1.0 / (n as f32);
        let center_v = QuadVertex {
            pos: to_ndc([cx * inv_n, cy * inv_n], vw, vh),
            uv,
            color: col,
        };
        if let Some(&first) = ring.first() {
            let mut prev = first;
            for &curr in ring.iter().skip(1).chain(std::iter::once(&first)) {
                if dist_sq(prev, curr) > EPS_SQ {
                    verts.push(center_v);
                    verts.push(QuadVertex {
                        pos: to_ndc(prev, vw, vh),
                        uv,
                        color: col,
                    });
                    verts.push(QuadVertex {
                        pos: to_ndc(curr, vw, vh),
                        uv,
                        color: col,
                    });
                }
                prev = curr;
            }
        }
    }

    verts
}

/// Expands each polyline segment of `path` into an oriented quad (2 triangles = 6 vertices)
/// of half-width `stroke_width * 0.5`, skipping zero-length segments cleanly (bevel-safe).
pub fn tessellate_stroke(
    path: &VectorPath,
    stroke_width: f32,
    color: Color,
    viewport_w: f32,
    viewport_h: f32,
    tolerance: f32,
) -> Vec<QuadVertex> {
    if !stroke_width.is_finite() || stroke_width <= 0.0 {
        return Vec::new();
    }
    let half_w = stroke_width * 0.5;
    let vw = safe_viewport_dim(viewport_w);
    let vh = safe_viewport_dim(viewport_h);
    let uv = GlyphAtlas::solid_uv();
    let col = color_to_rgba_f32(color);
    let subpaths = flatten_path(path, tolerance);
    let mut verts = Vec::new();

    for pts in subpaths {
        for pair in pts.windows(2) {
            let [p0, p1] = *pair else {
                continue;
            };
            let dx = p1[0] - p0[0];
            let dy = p1[1] - p0[1];
            let len_sq = dx * dx + dy * dy;
            if !len_sq.is_finite() || len_sq <= EPS_SQ {
                continue;
            }
            let len = len_sq.sqrt();
            let nx = (-dy / len) * half_w;
            let ny = (dx / len) * half_w;
            if !nx.is_finite() || !ny.is_finite() {
                continue;
            }
            let a = [p0[0] + nx, p0[1] + ny];
            let b = [p0[0] - nx, p0[1] - ny];
            let c = [p1[0] + nx, p1[1] + ny];
            let d = [p1[0] - nx, p1[1] - ny];
            let va = QuadVertex {
                pos: to_ndc(a, vw, vh),
                uv,
                color: col,
            };
            let vb = QuadVertex {
                pos: to_ndc(b, vw, vh),
                uv,
                color: col,
            };
            let vc = QuadVertex {
                pos: to_ndc(c, vw, vh),
                uv,
                color: col,
            };
            let vd = QuadVertex {
                pos: to_ndc(d, vw, vh),
                uv,
                color: col,
            };
            verts.extend_from_slice(&[va, vb, vc, vc, vb, vd]);
        }
    }

    verts
}

/// Single-draw-call GPU triangle batch produced by `VectorScene::build_gpu_batch`.
#[derive(Debug, Clone)]
pub struct VectorGpuBatch {
    pub vertices: Vec<QuadVertex>,
    pub draw_calls: usize,
    pub triangle_count: usize,
}

#[derive(Debug, Clone)]
enum SceneOp {
    Fill {
        path: VectorPath,
        color: Color,
    },
    Stroke {
        path: VectorPath,
        stroke_width: f32,
        color: Color,
    },
}

/// Retained sequence of filled and stroked vector paths rendered together as one batch or CPU AA image.
#[derive(Debug, Clone, Default)]
pub struct VectorScene {
    ops: Vec<SceneOp>,
}

impl VectorScene {
    pub fn new() -> Self {
        Self { ops: Vec::new() }
    }

    pub fn push_fill(&mut self, path: VectorPath, color: Color) {
        self.ops.push(SceneOp::Fill { path, color });
    }

    pub fn push_stroke(&mut self, path: VectorPath, stroke_width: f32, color: Color) {
        self.ops.push(SceneOp::Stroke {
            path,
            stroke_width,
            color,
        });
    }

    pub fn len(&self) -> usize {
        self.ops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Tessellates every fill and stroke in the scene into a single `QuadVertex` batch (at most 1 draw call).
    pub fn build_gpu_batch(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        tolerance: f32,
    ) -> VectorGpuBatch {
        let mut vertices = Vec::new();
        for op in &self.ops {
            match op {
                SceneOp::Fill { path, color } => {
                    vertices.extend(tessellate_fill_convex(
                        path, *color, viewport_w, viewport_h, tolerance,
                    ));
                }
                SceneOp::Stroke {
                    path,
                    stroke_width,
                    color,
                } => {
                    vertices.extend(tessellate_stroke(
                        path,
                        *stroke_width,
                        *color,
                        viewport_w,
                        viewport_h,
                        tolerance,
                    ));
                }
            }
        }
        let draw_calls = if vertices.is_empty() { 0 } else { 1 };
        let triangle_count = vertices.len() / 3;
        VectorGpuBatch {
            vertices,
            draw_calls,
            triangle_count,
        }
    }

    /// Deterministic CPU 4× supersampled (2×2 subpixel grid) AA rasterizer returning tightly packed RGBA8 bytes.
    /// Uses even-odd fill rules, Euclidean segment-distance strokes, and Porter-Duff source-over blending.
    pub fn rasterize_aa_rgba8(&self, width: u32, height: u32, bg: Color) -> Vec<u8> {
        let Some(pixel_count) = (width as usize).checked_mul(height as usize) else {
            return Vec::new();
        };
        let Some(byte_len) = pixel_count.checked_mul(4) else {
            return Vec::new();
        };
        if byte_len == 0 {
            return Vec::new();
        }

        let prepared: Vec<PreparedOp> = self
            .ops
            .iter()
            .filter_map(|op| match op {
                SceneOp::Fill { path, color } => {
                    let subpaths = flatten_path(path, RASTER_FLATNESS_TOLERANCE);
                    let bounds = compute_bounds(&subpaths, 0.0)?;
                    Some(PreparedOp {
                        subpaths,
                        bounds,
                        color: color_to_rgba_f32(*color),
                        half_w_sq: None,
                    })
                }
                SceneOp::Stroke {
                    path,
                    stroke_width,
                    color,
                } => {
                    if !stroke_width.is_finite() || *stroke_width <= 0.0 {
                        return None;
                    }
                    let half_w = *stroke_width * 0.5;
                    let subpaths = flatten_path(path, RASTER_FLATNESS_TOLERANCE);
                    let bounds = compute_bounds(&subpaths, half_w)?;
                    Some(PreparedOp {
                        subpaths,
                        bounds,
                        color: color_to_rgba_f32(*color),
                        half_w_sq: Some(half_w * half_w),
                    })
                }
            })
            .collect();

        let bg_rgba = color_to_rgba_f32(bg);
        let mut out = Vec::with_capacity(byte_len);

        for py in 0..height {
            let yf = py as f32;
            for px in 0..width {
                let xf = px as f32;
                let mut samples = [bg_rgba; 4];

                for op in &prepared {
                    let [min_x, min_y, max_x, max_y] = op.bounds;
                    if max_x < xf || min_x > xf + 1.0 || max_y < yf || min_y > yf + 1.0 {
                        continue;
                    }
                    for (dst, &[ox, oy]) in samples.iter_mut().zip(SUBPIXEL_OFFSETS.iter()) {
                        let sx = xf + ox;
                        let sy = yf + oy;
                        let hit = match op.half_w_sq {
                            None => point_in_even_odd(sx, sy, &op.subpaths),
                            Some(half_w_sq) => point_in_stroke(sx, sy, &op.subpaths, half_w_sq),
                        };
                        if hit {
                            *dst = source_over(op.color, *dst);
                        }
                    }
                }

                let mut pr = 0.0_f32;
                let mut pg = 0.0_f32;
                let mut pb = 0.0_f32;
                let mut pa = 0.0_f32;
                for s in &samples {
                    pr += s[0] * s[3];
                    pg += s[1] * s[3];
                    pb += s[2] * s[3];
                    pa += s[3];
                }
                let avg_a = pa * 0.25;
                let (r, g, b) = if pa > 1e-12 {
                    let inv = 1.0 / pa;
                    (pr * inv, pg * inv, pb * inv)
                } else {
                    (0.0, 0.0, 0.0)
                };
                out.extend_from_slice(&[
                    unit_to_u8(r),
                    unit_to_u8(g),
                    unit_to_u8(b),
                    unit_to_u8(avg_a),
                ]);
            }
        }

        out
    }
}

struct PreparedOp {
    subpaths: Vec<Vec<[f32; 2]>>,
    bounds: [f32; 4],
    color: [f32; 4],
    half_w_sq: Option<f32>,
}

fn flatten_quad(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    tolerance: f32,
    depth: usize,
    out: &mut Vec<[f32; 2]>,
) {
    let dx = 2.0 * p1[0] - p0[0] - p2[0];
    let dy = 2.0 * p1[1] - p0[1] - p2[1];
    let err_sq = dx * dx + dy * dy;
    let tol_limit_sq = 16.0 * tolerance * tolerance;
    if depth >= MAX_BEZIER_DEPTH || (err_sq.is_finite() && err_sq <= tol_limit_sq) {
        out.push(p2);
        return;
    }
    let p01 = midpoint(p0, p1);
    let p12 = midpoint(p1, p2);
    let p012 = midpoint(p01, p12);
    flatten_quad(p0, p01, p012, tolerance, depth + 1, out);
    flatten_quad(p012, p12, p2, tolerance, depth + 1, out);
}

fn flatten_cubic(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    p3: [f32; 2],
    tolerance: f32,
    depth: usize,
    out: &mut Vec<[f32; 2]>,
) {
    let ux = 3.0 * p1[0] - 2.0 * p0[0] - p3[0];
    let uy = 3.0 * p1[1] - 2.0 * p0[1] - p3[1];
    let vx = 3.0 * p2[0] - 2.0 * p3[0] - p0[0];
    let vy = 3.0 * p2[1] - 2.0 * p3[1] - p0[1];
    let err_sq = (ux * ux + uy * uy).max(vx * vx + vy * vy);
    let tol_limit_sq = 16.0 * tolerance * tolerance;
    if depth >= MAX_BEZIER_DEPTH || (err_sq.is_finite() && err_sq <= tol_limit_sq) {
        out.push(p3);
        return;
    }
    let p01 = midpoint(p0, p1);
    let p12 = midpoint(p1, p2);
    let p23 = midpoint(p2, p3);
    let p012 = midpoint(p01, p12);
    let p123 = midpoint(p12, p23);
    let p0123 = midpoint(p012, p123);
    flatten_cubic(p0, p01, p012, p0123, tolerance, depth + 1, out);
    flatten_cubic(p0123, p123, p23, p3, tolerance, depth + 1, out);
}

#[inline]
fn midpoint(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}

#[inline]
fn dist_sq(a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    dx * dx + dy * dy
}

#[inline]
fn safe_viewport_dim(d: f32) -> f32 {
    if d.is_finite() {
        d.max(1.0)
    } else {
        1.0
    }
}

#[inline]
fn to_ndc(p: [f32; 2], vp_w: f32, vp_h: f32) -> [f32; 2] {
    [(p[0] / vp_w) * 2.0 - 1.0, 1.0 - (p[1] / vp_h) * 2.0]
}

#[inline]
fn color_to_rgba_f32(c: Color) -> [f32; 4] {
    [
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        c.a as f32 / 255.0,
    ]
}

#[inline]
fn unit_to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline]
fn source_over(src: [f32; 4], dst: [f32; 4]) -> [f32; 4] {
    let sa = src[3];
    let da = dst[3];
    let inv_sa = 1.0 - sa;
    let out_a = sa + da * inv_sa;
    if out_a <= 1e-12 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let inv_out = 1.0 / out_a;
    [
        (src[0] * sa + dst[0] * da * inv_sa) * inv_out,
        (src[1] * sa + dst[1] * da * inv_sa) * inv_out,
        (src[2] * sa + dst[2] * da * inv_sa) * inv_out,
        out_a,
    ]
}

fn compute_bounds(subpaths: &[Vec<[f32; 2]>], pad: f32) -> Option<[f32; 4]> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut any = false;
    for pts in subpaths {
        for &p in pts {
            min_x = min_x.min(p[0]);
            min_y = min_y.min(p[1]);
            max_x = max_x.max(p[0]);
            max_y = max_y.max(p[1]);
            any = true;
        }
    }
    if !any {
        return None;
    }
    Some([min_x - pad, min_y - pad, max_x + pad, max_y + pad])
}

fn point_in_even_odd(x: f32, y: f32, subpaths: &[Vec<[f32; 2]>]) -> bool {
    let mut inside = false;
    for pts in subpaths {
        if pts.len() < 3 {
            continue;
        }
        if let Some(&first) = pts.first() {
            let mut prev = first;
            for &curr in pts.iter().skip(1).chain(std::iter::once(&first)) {
                let crosses_y = (prev[1] > y) != (curr[1] > y);
                if crosses_y {
                    let denom = curr[1] - prev[1];
                    if denom.abs() > 1e-12 {
                        let x_intersect = prev[0] + (y - prev[1]) * (curr[0] - prev[0]) / denom;
                        if x < x_intersect {
                            inside = !inside;
                        }
                    }
                }
                prev = curr;
            }
        }
    }
    inside
}

fn point_to_segment_dist_sq(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len_sq = abx * abx + aby * aby;
    if !len_sq.is_finite() || len_sq <= 1e-12 {
        return dist_sq(p, a);
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len_sq).clamp(0.0, 1.0);
    let q = [a[0] + t * abx, a[1] + t * aby];
    dist_sq(p, q)
}

fn point_in_stroke(x: f32, y: f32, subpaths: &[Vec<[f32; 2]>], half_w_sq: f32) -> bool {
    let p = [x, y];
    for pts in subpaths {
        for pair in pts.windows(2) {
            let [a, b] = *pair else {
                continue;
            };
            if point_to_segment_dist_sq(p, a, b) <= half_w_sq {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_quad_and_cubic_subdivision_converges_and_bounds_depth() {
        let mut flat_quad = VectorPath::new();
        flat_quad.move_to(0.0, 0.0).quad_to(50.0, 0.0, 100.0, 0.0);
        let flat_polys = flatten_path(&flat_quad, 0.5);
        assert_eq!(flat_polys.len(), 1);
        assert_eq!(flat_polys[0].len(), 2);

        let mut quad = VectorPath::new();
        quad.move_to(0.0, 0.0).quad_to(100.0, 200.0, 200.0, 0.0);
        let coarse = flatten_path(&quad, 4.0);
        let fine = flatten_path(&quad, 0.25);
        let clamped_zero = flatten_path(&quad, 0.0);
        let clamped_neg = flatten_path(&quad, -5.0);
        assert!(fine[0].len() > coarse[0].len());
        assert_eq!(clamped_zero, clamped_neg);
        assert!(clamped_zero[0].len() >= fine[0].len());

        // Analytical midpoint of quadratic Bezier is (100, 100).
        let min_mid_err = fine[0]
            .iter()
            .map(|&p| dist_sq(p, [100.0, 100.0]).sqrt())
            .fold(f32::INFINITY, f32::min);
        assert!(min_mid_err < 1.0);

        // Huge cubic curve with ultra-tiny tolerance must terminate strictly at MAX_BEZIER_DEPTH.
        let mut huge_cubic = VectorPath::new();
        huge_cubic
            .move_to(0.0, 0.0)
            .cubic_to(0.0, 1.0e6, 1.0e6, 1.0e6, 1.0e6, 0.0);
        let bounded = flatten_path(&huge_cubic, 1.0e-9);
        assert_eq!(bounded.len(), 1);
        assert!(bounded[0].len() <= (1usize << MAX_BEZIER_DEPTH) + 1);
        assert_eq!(bounded[0].first().copied(), Some([0.0, 0.0]));
        assert_eq!(bounded[0].last().copied(), Some([1.0e6, 0.0]));
    }

    #[test]
    fn rounded_rect_and_circle_tessellate_into_single_draw_call_ndc_vertices() {
        let empty = VectorScene::new();
        let empty_batch = empty.build_gpu_batch(200.0, 100.0, 0.5);
        assert_eq!(empty_batch.draw_calls, 0);
        assert_eq!(empty_batch.triangle_count, 0);
        assert!(empty_batch.vertices.is_empty());

        // Corner radius larger than half min dimension is clamped cleanly.
        let rr = VectorPath::rounded_rect(10.0, 10.0, 80.0, 40.0, 999.0);
        let quad_count = rr
            .verbs()
            .iter()
            .filter(|v| matches!(v, PathVerb::QuadTo(..)))
            .count();
        assert_eq!(quad_count, 4);
        assert_eq!(
            rr.verbs().first().copied(),
            Some(PathVerb::MoveTo(30.0, 10.0))
        );

        let circle = VectorPath::circle(140.0, 50.0, 30.0);
        let cubic_count = circle
            .verbs()
            .iter()
            .filter(|v| matches!(v, PathVerb::CubicTo(..)))
            .count();
        assert_eq!(cubic_count, 4);

        // Zero-length segments in a stroke path must be skipped without NaNs or infinities.
        let mut degenerate = VectorPath::new();
        degenerate
            .move_to(50.0, 50.0)
            .line_to(50.0, 50.0)
            .line_to(60.0, 50.0)
            .line_to(60.0, 50.0);

        let mut scene = VectorScene::new();
        scene.push_fill(rr, Color::rgb(64, 156, 255));
        scene.push_stroke(circle, 3.0, Color::rgb(255, 214, 70));
        scene.push_stroke(degenerate, 4.0, Color::rgb(255, 255, 255));
        assert_eq!(scene.len(), 3);
        assert!(!scene.is_empty());

        let batch = scene.build_gpu_batch(200.0, 100.0, 0.5);
        assert_eq!(batch.draw_calls, 1);
        assert!(!batch.vertices.is_empty());
        assert_eq!(batch.vertices.len() % 3, 0);
        assert_eq!(batch.triangle_count, batch.vertices.len() / 3);

        let solid_uv = GlyphAtlas::solid_uv();
        for v in &batch.vertices {
            assert!(v.pos[0].is_finite() && v.pos[1].is_finite());
            assert!(v.pos[0] >= -1.0 && v.pos[0] <= 1.0);
            assert!(v.pos[1] >= -1.0 && v.pos[1] <= 1.0);
            assert_eq!(v.uv, solid_uv);
            for ch in v.color {
                assert!((0.0..=1.0).contains(&ch));
            }
        }
    }

    #[test]
    fn vector_scene_cpu_aa_rasterizer_renders_shapes_deterministically() {
        let bg = Color::rgb(10, 20, 30);
        let fill_col = Color::rgb(220, 60, 80);
        let stroke_col = Color::rgb(240, 240, 250);

        let mut scene = VectorScene::new();
        scene.push_fill(
            VectorPath::rounded_rect(8.0, 8.0, 28.0, 24.0, 6.0),
            fill_col,
        );
        scene.push_fill(
            VectorPath::circle(44.0, 36.0, 14.0),
            Color {
                r: 40,
                g: 180,
                b: 240,
                a: 160,
            },
        );
        scene.push_stroke(VectorPath::circle(44.0, 36.0, 14.0), 2.5, stroke_col);

        let img_a = scene.rasterize_aa_rgba8(64, 64, bg);
        let img_b = scene.rasterize_aa_rgba8(64, 64, bg);
        assert_eq!(img_a.len(), 64 * 64 * 4);
        assert_eq!(img_a, img_b);

        let pixel_at = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
            let idx = (y * 64 + x) * 4;
            [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
        };

        // Top-left corner outside all shapes matches exact background color.
        assert_eq!(pixel_at(&img_a, 1, 1), [bg.r, bg.g, bg.b, bg.a]);
        // Center of opaque rounded rect matches exact fill color.
        assert_eq!(
            pixel_at(&img_a, 22, 20),
            [fill_col.r, fill_col.g, fill_col.b, fill_col.a]
        );
        // Center of translucent circle over background must blend cleanly between bg and circle color.
        let center_circle = pixel_at(&img_a, 44, 36);
        assert!(center_circle[0] > bg.r && center_circle[0] < 40);
        assert!(center_circle[1] > bg.g && center_circle[1] < 180);
        assert!(center_circle[2] > bg.b && center_circle[2] < 240);
        assert_eq!(center_circle[3], 255);

        // At least one pixel must be partially blended (AA edge or translucent blend) and not pure bg/fill/stroke.
        let has_intermediate = img_a.as_chunks::<4>().0.iter().any(|&px| {
            px != [bg.r, bg.g, bg.b, bg.a]
                && px != [fill_col.r, fill_col.g, fill_col.b, fill_col.a]
                && px != [stroke_col.r, stroke_col.g, stroke_col.b, stroke_col.a]
        });
        assert!(has_intermediate);
    }
}
