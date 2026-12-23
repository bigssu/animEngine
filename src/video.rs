//! 참고 영상에서 사람(동물)의 윤곽을 뽑는다. 이미지 폴더는 직접 읽고, 영상 파일은 ffmpeg로 푼다.
use crate::glb::Res;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

pub struct Frame { pub w: usize, pub h: usize, pub px: Vec<[u8; 4]> }
/// 윤곽. 1이면 대상이다. 긴 영상에서 메모리를 아끼려고 점마다 1비트로 둔다.
#[derive(Clone)]
pub struct Mask { pub w: usize, pub h: usize, bits: Vec<u64> }
impl Mask {
    pub fn new(w: usize, h: usize, on: &[bool]) -> Mask {
        Mask { w, h, bits: on.chunks(64).map(|c| c.iter().enumerate().fold(0, |a, (k, v)| a | (*v as u64) << k)).collect() }
    }
    pub fn on(&self, i: usize) -> bool { self.bits[i / 64] >> (i % 64) & 1 == 1 }
}

pub struct Opts { pub fps: f32, pub src_fps: Option<f32>, pub background: String, pub threshold: Option<f32>, pub crop: Option<[f32; 4]>, pub ffmpeg: String, pub trim: Option<[f32; 2]>, pub remove_shadow: bool }

const MAX_H: usize = 360;
/// 초당 30프레임이면 60초. 끝 프레임까지 넣어 하나 더 받는다.
const MAX_FRAMES: usize = 1801;
fn too_long(path: &Path, fps: f32) -> String {
    format!("{}: 영상이 너무 깁니다. fps가 {fps}이면 한 번에 {}초까지 읽습니다. trim으로 구간을 나눠 주세요", path.display(), (MAX_FRAMES - 1) as f32 / fps)
}

/// 이름 속 숫자를 숫자로 비교한다. 그래야 2.png가 10.png보다 앞에 온다.
fn name_order(a: &Path, b: &Path) -> std::cmp::Ordering {
    let parts = |p: &Path| -> Vec<(bool, usize, String)> {
        let s = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let c: Vec<char> = s.chars().collect();
        // 숫자는 앞의 0을 뗀 뒤 자릿수, 값 순서로 비교한다.
        c.chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit()).map(|g| {
            let t: String = g.iter().collect();
            if g[0].is_ascii_digit() { let t = t.trim_start_matches('0'); (false, t.len(), t.into()) } else { (true, 0, t) }
        }).collect()
    };
    parts(a).cmp(&parts(b)).then_with(|| a.cmp(b))
}

fn shrink(f: Frame) -> Frame {
    let k = f.h.div_ceil(MAX_H);
    if k <= 1 { return f; }
    let (w, h) = (f.w / k, f.h / k);
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h { for x in 0..w {
        let mut s = [0u32; 4];
        for j in 0..k { for i in 0..k { let p = f.px[(y * k + j) * f.w + x * k + i]; for c in 0..4 { s[c] += p[c] as u32; } } }
        px.push(s.map(|v| (v / (k * k) as u32) as u8));
    } }
    Frame { w, h, px }
}

fn read_png(p: &Path) -> Res<Frame> {
    let e = |x: String| format!("{}: {x}", p.display());
    let mut d = png::Decoder::new(BufReader::new(std::fs::File::open(p).map_err(|x| e(x.to_string()))?));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|x| e(x.to_string()))?;
    let mut b = vec![0; r.output_buffer_size().ok_or_else(|| e("이미지가 너무 큽니다".into()))?];
    let i = r.next_frame(&mut b).map_err(|x| e(x.to_string()))?;
    let n = i.color_type.samples();
    let px = b[..i.buffer_size()].chunks_exact(n).map(|c| match n { 1 => [c[0], c[0], c[0], 255], 2 => [c[0], c[0], c[0], c[1]], 3 => [c[0], c[1], c[2], 255], _ => [c[0], c[1], c[2], c[3]] }).collect();
    Ok(shrink(Frame { w: i.width as usize, h: i.height as usize, px }))
}

/// 프레임을 하나씩 넘겨준다. 전체를 메모리에 올리지 않는다.
fn each(path: &Path, o: &Opts, f: &mut dyn FnMut(Frame) -> Res<()>) -> Res<usize> {
    let mut n = 0;
    if path.is_dir() {
        let mut v: Vec<PathBuf> = std::fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"))).collect();
        v.sort_by(|a, b| name_order(a, b));
        if v.is_empty() { return Err(format!("PNG 이미지가 없습니다: {}", path.display())); }
        let step = o.src_fps.unwrap_or(o.fps) / o.fps;
        let (a, b) = o.trim.map_or((0, usize::MAX), |t| ((t[0].max(0.) * o.fps).round() as usize, (t[1].max(0.) * o.fps).round() as usize));
        while (((a + n) as f32 * step).round() as usize) < v.len() && a + n <= b {
            if n == MAX_FRAMES { return Err(too_long(path, o.fps)); }
            f(read_png(&v[((a + n) as f32 * step).round() as usize])?)?;
            n += 1;
        }
        return Ok(n);
    }
    if !path.exists() { return Err(format!("참고 영상이 없습니다: {}", path.display())); }
    let mut c = std::process::Command::new(&o.ffmpeg)
        .args(["-v", "error"]).args(o.trim.iter().flat_map(|t| ["-ss".into(), t[0].max(0.).to_string(), "-t".into(), (t[1] - t[0]).max(0.).to_string()])).arg("-i").arg(path)
        .args(["-vf", &format!("fps={},scale=-2:'min({MAX_H},ih)'", o.fps), "-frames:v", &(MAX_FRAMES + 1).to_string(), "-f", "image2pipe", "-c:v", "ppm", "-"])
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()
        .map_err(|_| "영상 파일을 읽으려면 ffmpeg가 필요합니다. 설치하거나 작업 파일의 ffmpeg에 실행 파일 위치를 적어 주세요. PNG 이미지 폴더는 ffmpeg 없이 쓸 수 있습니다".to_string())?;
    let mut r = BufReader::new(c.stdout.take().unwrap());
    let res = (|| -> Res<()> {
        loop {
            let mut head = vec![];
            while head.len() < 4 {
                let mut l = String::new();
                if r.read_line(&mut l).map_err(|e| e.to_string())? == 0 { return Ok(()); }
                head.extend(l.split_whitespace().map(String::from));
            }
            let (w, h): (usize, usize) = (head[1].parse().map_err(|_| "ffmpeg 출력 오류")?, head[2].parse().map_err(|_| "ffmpeg 출력 오류")?);
            if n == MAX_FRAMES { return Err(too_long(path, o.fps)); }
            let mut b = vec![0; w * h * 3];
            r.read_exact(&mut b).map_err(|e| e.to_string())?;
            f(Frame { w, h, px: b.chunks_exact(3).map(|c| [c[0], c[1], c[2], 255]).collect() })?;
            n += 1;
        }
    })();
    drop(r);
    let mut err = String::new();
    if let Some(mut e) = c.stderr.take() { let _ = e.read_to_string(&mut err); }
    let _ = c.wait();
    res?;
    if n == 0 { return Err(format!("영상을 읽지 못했습니다: {} {}", path.display(), err.trim())); }
    Ok(n)
}

fn diff(a: [u8; 4], b: [u8; 3]) -> u8 { (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap() }

/// 자를 범위(왼, 위, 오른, 아래 픽셀). 양옆이나 위아래의 검은 띠는 자동으로 뺀다.
fn region(f: &Frame, crop: Option<[f32; 4]>) -> [usize; 4] {
    if let Some(c) = crop {
        let q = |v: f32, n: usize| ((v.clamp(0., 1.) * n as f32) as usize).min(n);
        return [q(c[0], f.w), q(c[1], f.h), q(c[2], f.w), q(c[3], f.h)];
    }
    let dark = |p: &[u8; 4]| p[3] == 255 && p[..3].iter().all(|v| *v < 14);
    let col = |x: usize| (0..f.h).all(|y| dark(&f.px[y * f.w + x]));
    let row = |y: usize| f.px[y * f.w..(y + 1) * f.w].iter().all(dark);
    let (mut a, mut b, mut c, mut d) = (0, 0, f.w, f.h);
    // 배경 전체가 검은 영상은 띠가 아니므로 자르지 않는다.
    let mid = [f.px[f.w / 2], f.px[(f.h - 1) * f.w + f.w / 2]];
    if !mid.iter().all(dark) { while a < f.w / 2 - 1 && col(a) { a += 1; } while c > f.w / 2 + 1 && col(c - 1) { c -= 1; } }
    let side = [f.px[f.h / 2 * f.w], f.px[f.h / 2 * f.w + f.w - 1]];
    if !side.iter().all(dark) { while b < f.h / 2 - 1 && row(b) { b += 1; } while d > f.h / 2 + 1 && row(d - 1) { d -= 1; } }
    if a > 0 || c < f.w { a = (a + 1).min(f.w / 2); c = (c - 1).max(f.w / 2 + 1); }
    [a, b, c, d]
}

enum Bg { Alpha, White, Plain, Static(Vec<[u8; 3]>) }

pub fn masks(path: &Path, o: &Opts) -> Res<(Vec<Mask>, &'static str)> {
    let (mut reg, mut size, mut kind) = ([0; 4], (0, 0), Bg::Plain);
    let mut samples: Vec<Vec<[u8; 3]>> = vec![];
    // 첫 번째로 훑으면서 배경 종류를 정한다.
    let (mut alpha, mut two, mut rough, mut seen) = (true, true, 0f32, 0usize);
    let mut stride = 1;
    let total = each(path, o, &mut |f| {
        if f.w < 8 || f.h < 8 { return Err(format!("이미지가 너무 작습니다: {}", path.display())); }
        if seen == 0 { reg = region(&f, o.crop); size = (f.w, f.h); if reg[2] < reg[0] + 8 || reg[3] < reg[1] + 8 { return Err("crop 범위가 너무 작습니다".into()); } }
        if (f.w, f.h) != size { return Err(format!("프레임 크기가 서로 다릅니다: {}", path.display())); }
        let n = f.px.len() as f32;
        alpha &= f.px.iter().filter(|p| p[3] < 128).count() as f32 > 0.05 * n;
        two &= f.px.iter().filter(|p| p[0].max(p[1]).max(p[2]) > 40 && p[0].min(p[1]).min(p[2]) < 215).count() as f32 <= 0.03 * n;
        // 네 모서리 색을 이은 부드러운 배경에서 벗어난 테두리의 비율
        let q = corners(&f, reg);
        let b = border(&f, reg);
        rough = rough.max(b.iter().filter(|(p, u, v)| diff([p[0], p[1], p[2], 0], blend(&q, *u, *v)) > 22).count() as f32 / b.len() as f32);
        if seen % stride == 0 {
            samples.push(f.px.iter().map(|p| [p[0], p[1], p[2]]).collect());
            if samples.len() > 24 { let mut k = 0; samples.retain(|_| { k += 1; k % 2 == 1 }); stride *= 2; }
        }
        seen += 1;
        Ok(())
    })?;
    if total < 2 { return Err(format!("프레임이 두 장 이상 필요합니다: {}", path.display())); }
    let make_static = || Bg::Static((0..size.0 * size.1).map(|i| { let mut c = [0u8; 3]; for (k, v) in c.iter_mut().enumerate() { let mut x: Vec<u8> = samples.iter().map(|s| s[i][k]).collect(); x.sort_unstable(); *v = x[x.len() / 2]; } c }).collect());
    let name = match o.background.as_str() {
        "auto" => if alpha { "alpha" } else if two { "mask" } else if rough < 0.12 { "plain" } else { "static" },
        "alpha" => "alpha", "mask" => "mask", "plain" => "plain", "static" => "static",
        x => return Err(format!("background는 auto, plain, static, mask, alpha 중 하나여야 합니다: {x}")),
    };
    kind = match name { "alpha" => Bg::Alpha, "mask" => Bg::White, "static" => make_static(), _ => { let _ = kind; Bg::Plain } };
    drop(samples);
    let mut out = vec![];
    each(path, o, &mut |f| {
        let (w, h) = (reg[2] - reg[0], reg[3] - reg[1]);
        let at = |x: usize, y: usize| f.px[(y + reg[1]) * f.w + x + reg[0]];
        let d: Vec<u8> = match &kind {
            Bg::Alpha => (0..w * h).map(|i| at(i % w, i / w)[3]).collect(),
            Bg::White => (0..w * h).map(|i| at(i % w, i / w)[1]).collect(),
            Bg::Static(b) => (0..w * h).map(|i| { let (p, c) = (at(i % w, i / w), b[(i / w + reg[1]) * f.w + i % w + reg[0]]); if o.remove_shadow && shadow(p, c) { 0 } else { diff(p, c) } }).collect(),
            Bg::Plain => {
                // 밝기가 서서히 변하는 배경에 맞춰 같은 높이의 양 끝 색을 이어 쓴다.
                let e = (w / 40).max(2);
                let line = |y: usize, l: bool| -> [u8; 3] { let mut v = vec![]; for yy in y.saturating_sub(3)..(y + 4).min(h) { for x in 0..e { let p = at(if l { x } else { w - 1 - x }, yy); v.push([p[0], p[1], p[2]]); } } median(&v) };
                let q = corners(&f, reg);
                let mut v = Vec::with_capacity(w * h);
                for y in 0..h {
                    let ok = |c: [u8; 3], u: f32| { let all = blend(&q, u, y as f32 / h as f32); if diff([c[0], c[1], c[2], 0], all) > 45 { all } else { c } };
                    let (a, b) = (ok(line(y, true), 0.), ok(line(y, false), 1.));
                    for x in 0..w { let t = x as f32 / w as f32; let c = [0, 1, 2].map(|k| (a[k] as f32 * (1. - t) + b[k] as f32 * t) as u8); v.push(if o.remove_shadow && shadow(at(x, y), c) { 0 } else { diff(at(x, y), c) }); }
                }
                v
            }
        };
        let th = o.threshold.unwrap_or(match kind { Bg::Alpha | Bg::White => 128., _ => otsu(&d).clamp(16., 48.) });
        out.push(clean(w, h, d.iter().map(|v| *v as f32 >= th).collect()));
        Ok(())
    })?;
    if out.iter().all(|m| m.bits.iter().all(|x| *x == 0)) { return Err(format!("윤곽을 찾지 못했습니다: {}. background나 threshold를 조절해 주세요", path.display())); }
    Ok((out, name))
}

/// 바닥 그림자: 배경과 색조는 같고 밝기만 어둡다.
fn shadow(p: [u8; 4], b: [u8; 3]) -> bool {
    let (ps, bs) = (p[..3].iter().map(|v| *v as f32).sum::<f32>() + 1., b.iter().map(|v| *v as f32).sum::<f32>() + 1.);
    let k = ps / bs;
    (0.4..0.97).contains(&k) && (0..3).all(|c| (p[c] as f32 / ps - b[c] as f32 / bs).abs() < 0.02)
}
/// 테두리의 색과 그 위치(0~1)
fn border(f: &Frame, r: [usize; 4]) -> Vec<([u8; 3], f32, f32)> {
    let mut v = vec![];
    let (w, h) = ((r[2] - r[0]) as f32, (r[3] - r[1]) as f32);
    let mut p = |x: usize, y: usize| { let c = f.px[y * f.w + x]; v.push(([c[0], c[1], c[2]], (x - r[0]) as f32 / w, (y - r[1]) as f32 / h)); };
    for x in (r[0]..r[2]).step_by(2) { p(x, r[1]); p(x, r[1] + 1); }
    for y in (r[1]..r[3]).step_by(2) { p(r[0], y); p(r[2] - 1, y); }
    v
}
/// 네 모서리(왼위, 오른위, 왼아래, 오른아래)의 대표 색
fn corners(f: &Frame, r: [usize; 4]) -> [[u8; 3]; 4] {
    let (a, b) = (((r[2] - r[0]) / 16).max(2), ((r[3] - r[1]) / 16).max(2));
    std::array::from_fn(|k| {
        let mut v = vec![];
        for j in 0..b { for i in 0..a { let c = f.px[(if k < 2 { r[1] + j } else { r[3] - 1 - j }) * f.w + if k % 2 == 0 { r[0] + i } else { r[2] - 1 - i }]; v.push([c[0], c[1], c[2]]); } }
        median(&v)
    })
}
fn blend(q: &[[u8; 3]; 4], u: f32, v: f32) -> [u8; 3] { [0, 1, 2].map(|c| ((q[0][c] as f32 * (1. - u) + q[1][c] as f32 * u) * (1. - v) + (q[2][c] as f32 * (1. - u) + q[3][c] as f32 * u) * v) as u8) }
fn median(v: &[[u8; 3]]) -> [u8; 3] { [0, 1, 2].map(|k| { let mut x: Vec<u8> = v.iter().map(|c| c[k]).collect(); x.sort_unstable(); x[x.len() / 2] }) }

fn otsu(d: &[u8]) -> f32 {
    let mut h = [0f64; 256];
    for v in d { h[*v as usize] += 1.; }
    let n = d.len() as f64;
    let sum: f64 = h.iter().enumerate().map(|(i, c)| i as f64 * c).sum();
    let (mut w, mut s, mut best, mut at) = (0., 0., 0., 0);
    for (i, c) in h.iter().enumerate() {
        w += c; s += i as f64 * c;
        if w == 0. || w == n { continue; }
        let v = w * (n - w) * (s / w - (sum - s) / (n - w)).powi(2);
        if v > best { best = v; at = i; }
    }
    at as f32 * 0.6
}

/// 작은 얼룩과 구멍을 없애고 가장 큰 덩어리를 남긴다.
fn clean(w: usize, h: usize, mut on: Vec<bool>) -> Mask {
    for (target, keep) in [(true, 0.04), (false, 0.004)] {
        let mut id = vec![0u32; w * h];
        let mut size = vec![(0usize, false)];
        let mut st = vec![];
        for i in 0..w * h {
            if on[i] != target || id[i] != 0 { continue; }
            let k = size.len() as u32;
            let (mut n, mut edge) = (0, false);
            id[i] = k;
            st.push(i);
            while let Some(j) = st.pop() {
                n += 1;
                let (x, y) = (j % w, j / w);
                edge |= x == 0 || y == 0 || x == w - 1 || y == h - 1;
                let mut go = |q: usize| if on[q] == target && id[q] == 0 { id[q] = k; st.push(q); };
                if x > 0 { go(j - 1); } if x + 1 < w { go(j + 1); } if y > 0 { go(j - w); } if y + 1 < h { go(j + w); }
            }
            size.push((n, edge));
        }
        let big = size.iter().map(|s| s.0).max().unwrap_or(0) as f32;
        for i in 0..w * h { if id[i] > 0 { let (n, edge) = size[id[i] as usize]; if (n as f32) < keep * big && (target || !edge) { on[i] = !target; } } }
    }
    Mask::new(w, h, &on)
}
