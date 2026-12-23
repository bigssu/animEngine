//! 그래픽카드 없이 CPU로 그리는 확인용 렌더러
use crate::glb::Prim;
use glam::{vec3, Quat, Vec3};

pub const BACK: [u8; 3] = [38, 41, 52];
pub struct Img { pub w: usize, pub h: usize, pub px: Vec<[u8; 3]>, z: Vec<f32> }
impl Img {
    pub fn new(w: usize, h: usize) -> Self { Img { w, h, px: vec![BACK; w * h], z: vec![f32::MIN; w * h] } }
    fn tri(&mut self, p: [Vec3; 3], c: [Vec3; 3], alpha: f32) {
        let a = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
        if a.abs() < 1e-6 { return; }
        let f = |g: fn(f32, f32) -> f32, k: usize| g(g(p[0][k], p[1][k]), p[2][k]);
        let (x0, x1) = (f(f32::min, 0).max(0.) as usize, (f(f32::max, 0).max(-1.) + 1.) as usize);
        let (y0, y1) = (f(f32::min, 1).max(0.) as usize, (f(f32::max, 1).max(-1.) + 1.) as usize);
        for y in y0..y1.min(self.h) {
            for x in x0..x1.min(self.w) {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let e = |i: usize, j: usize| (p[j].x - p[i].x) * (py - p[i].y) - (p[j].y - p[i].y) * (px - p[i].x);
                let (u, v, w) = (e(1, 2) / a, e(2, 0) / a, e(0, 1) / a);
                if u < 0. || v < 0. || w < 0. { continue; }
                let z = u * p[0].z + v * p[1].z + w * p[2].z;
                let i = y * self.w + x;
                if z <= self.z[i] { continue; }
                self.z[i] = z;
                let c = c[0] * u + c[1] * v + c[2] * w;
                for k in 0..3 { self.px[i][k] = (self.px[i][k] as f32 * (1. - alpha) + c[k].clamp(0., 1.) * 255. * alpha) as u8; }
            }
        }
    }
    /// 그려진 부분만 불투명한 검은 그림자로 저장한다.
    pub fn save_shadow(&self, path: &std::path::Path) -> Result<(), String> {
        let d: Vec<u8> = self.px.iter().flat_map(|p| [0, 0, 0, if *p == BACK { 0 } else { 255 }]).collect();
        self.write(path, png::ColorType::Rgba, &d)
    }
    pub fn save(&self, path: &std::path::Path) -> Result<(), String> { self.write(path, png::ColorType::Rgb, self.px.as_flattened()) }
    fn write(&self, path: &std::path::Path, c: png::ColorType, d: &[u8]) -> Result<(), String> {
        let f = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut e = png::Encoder::new(std::io::BufWriter::new(f), self.w as u32, self.h as u32);
        e.set_color(c);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().and_then(|mut w| w.write_image_data(d)).map_err(|e| e.to_string())
    }
}

pub struct View { pub yaw: f32, pub pitch: f32 }
pub const VIEWS: [View; 2] = [View { yaw: -0.6, pitch: 0.22 }, View { yaw: -std::f32::consts::FRAC_PI_2, pitch: 0.06 }];

/// frames[i]: 메시별 정점. 모든 칸에 같은 배율을 써서 크기를 비교할 수 있다.
pub fn sheet(prims: &[&Prim], frames: &[Vec<Vec<Vec3>>], cell: usize, shadow: bool) -> Img {
    let cams: Vec<Quat> = VIEWS.iter().map(|v| Quat::from_rotation_x(v.pitch) * Quat::from_rotation_y(v.yaw)).collect();
    let (mut lo, mut hi) = (vec![Vec3::MAX; 2], vec![Vec3::MIN; 2]);
    for f in frames { for v in f.iter().flatten() { for c in 0..2 { let q = cams[c] * *v; lo[c] = lo[c].min(q); hi[c] = hi[c].max(q); } } }
    let ext = (0..2).map(|c| (hi[c] - lo[c]).x.max((hi[c] - lo[c]).y)).fold(1e-6, f32::max);
    let sc = cell as f32 * 0.88 / ext;
    let cells: Vec<Img> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..2 * frames.len()).map(|k| {
            let (c, f) = (k / frames.len(), &frames[k % frames.len()]);
            let (cam, mid) = (cams[c], (lo[c] + hi[c]) / 2.);
            s.spawn(move || {
                let mut im = Img::new(cell, cell);
                let cut = shadow;
                let pr = |v: Vec3| { let q = cam * v - mid; vec3(cell as f32 / 2. + q.x * sc, cell as f32 / 2. - q.y * sc, q.z) };
                let light = vec3(0.45, 1., 0.55).normalize();
                if !cut { for (p, vs) in prims.iter().zip(f) {
                    let flat: Vec<Vec3> = vs.iter().map(|v| pr(*v - light * (v.y / light.y)) - Vec3::Z * 1e3).collect();
                    for t in p.idx.chunks_exact(3) { im.tri([flat[t[0] as usize], flat[t[1] as usize], flat[t[2] as usize]], [vec3(0.08, 0.09, 0.12); 3], 1.); }
                } }
                for (p, vs) in prims.iter().zip(f) {
                    if cut { let q: Vec<Vec3> = vs.iter().map(|v| pr(*v)).collect(); for t in p.idx.chunks_exact(3) { im.tri([t[0], t[1], t[2]].map(|i| q[i as usize]), [Vec3::ONE; 3], 1.); } continue; }
                    let mut n = vec![Vec3::ZERO; vs.len()];
                    for t in p.idx.chunks_exact(3) {
                        let [a, b, c] = [t[0], t[1], t[2]].map(|i| i as usize);
                        let k = (vs[b] - vs[a]).cross(vs[c] - vs[a]);
                        for i in [a, b, c] { n[i] += k; }
                    }
                    let col = Vec3::from_array(p.color).powf(0.6);
                    let sh: Vec<Vec3> = n.iter().map(|n| { let n = n.normalize_or(Vec3::Y); col * (0.35 + 0.65 * n.dot(light).max(0.) + 0.12 * n.dot(-light).max(0.)) }).collect();
                    let q: Vec<Vec3> = vs.iter().map(|v| pr(*v)).collect();
                    for t in p.idx.chunks_exact(3) { let i = [t[0], t[1], t[2]].map(|i| i as usize); im.tri(i.map(|i| q[i]), i.map(|i| sh[i]), 1.); }
                }
                im
            })
        }).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut out = Img::new(cell * frames.len(), cell * 2);
    for (k, c) in cells.iter().enumerate() {
        let (ox, oy) = (k % frames.len() * cell, k / frames.len() * cell);
        for y in 0..cell { out.px[(oy + y) * cell * frames.len() + ox..][..cell].copy_from_slice(&c.px[y * cell..][..cell]); }
    }
    out
}

/// 테스트 영상 한 장면. 배경은 위아래로 밝기가 변하는 회색 벽이다.
pub fn shot(prims: &[&Prim], verts: &[Vec<Vec3>], cam: &crate::fit::Cam, w: usize, h: usize) -> Img {
    let mut im = Img::new(w, h);
    for y in 0..h { let c = (205. - 35. * y as f32 / h as f32) as u8; im.px[y * w..(y + 1) * w].fill([c, c, c.saturating_sub(6)]); }
    let light = vec3(0.4, 0.8, 0.6).normalize();
    for (p, vs) in prims.iter().zip(verts) {
        let q: Vec<Vec3> = vs.iter().map(|v| cam.project(*v)).collect();
        let col = Vec3::from_array(p.color).powf(0.6) * 0.75;
        for t in p.idx.chunks_exact(3) {
            let i = [t[0], t[1], t[2]].map(|i| i as usize);
            let n = (vs[i[1]] - vs[i[0]]).cross(vs[i[2]] - vs[i[0]]).normalize_or(Vec3::Y);
            im.tri(i.map(|i| q[i]), [col * (0.35 + 0.5 * n.dot(light).abs()); 3], 1.);
        }
    }
    im
}

/// 폭이 같은 두 이미지를 위아래로 붙인다.
pub fn stack(a: &std::path::Path, b: &std::path::Path, out: &std::path::Path) -> Result<(), String> {
    let read = |p: &std::path::Path| -> Result<Img, String> {
        let mut d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(p).map_err(|e| e.to_string())?));
        d.set_transformations(png::Transformations::normalize_to_color8());
        let mut r = d.read_info().map_err(|e| e.to_string())?;
        let mut v = vec![0; r.output_buffer_size().ok_or("이미지가 너무 큽니다")?];
        let i = r.next_frame(&mut v).map_err(|e| e.to_string())?;
        let n = i.color_type.samples();
        if n < 3 { return Err("컬러 이미지가 아닙니다".into()); }
        Ok(Img { w: i.width as usize, h: i.height as usize, px: v[..i.buffer_size()].chunks(n).map(|c| [c[0], c[1], c[2]]).collect(), z: vec![] })
    };
    let (mut a, b) = (read(a)?, read(b)?);
    if a.w != b.w { return Err("두 이미지의 폭이 다릅니다".into()); }
    a.h += b.h;
    a.px.extend(b.px);
    a.save(out)
}
