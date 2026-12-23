//! 영상의 윤곽에 3D 캐릭터를 통째로 끼워 맞춘다.
//! 1) 동작 모음에서 비슷한 자세를 골라 이어 붙이고 2) 모든 카메라의 윤곽 차이가 줄도록 자세를 조금씩 고친다.
use crate::glb::{Prim, Res, Skin};
use crate::rig::*;
use crate::video::Mask;
use glam::{Affine3A, Mat4, Quat, Vec3, Vec3A};
use serde_json::{json, Value};
use std::collections::HashMap;

const BODY: f32 = 116.; // 서 있는 캐릭터의 작업 해상도(픽셀)
const SHARP: f32 = 190.; // 마지막에 다듬을 때의 해상도
const ROWS: usize = 240;
const WORDS: usize = 4;
const COLS: usize = WORDS * 64;
const CELL: usize = 4;
const GW: usize = COLS / CELL;
const GH: usize = ROWS / CELL;

#[derive(Clone)]
pub struct Bits(Box<[[u64; WORDS]; ROWS]>);
impl Bits {
    fn new() -> Self { Bits(Box::new([[0; WORDS]; ROWS])) }
    fn clear(&mut self) { *self.0 = [[0; WORDS]; ROWS]; }
    #[inline(always)]
    fn tri(&mut self, p: [[f32; 2]; 3], cull: bool) {
        if cull && (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]) > 0. { return; }
        // 기본 CPU 명령만으로 빠르게 올림한다.
        #[inline(always)]
        fn up(x: f32) -> i32 { let i = x as i32; i + ((i as f32) < x) as i32 }
        let (mut a, mut b, mut c) = (p[0], p[1], p[2]);
        if b[1] < a[1] { std::mem::swap(&mut a, &mut b); }
        if c[1] < b[1] { std::mem::swap(&mut b, &mut c); if b[1] < a[1] { std::mem::swap(&mut a, &mut b); } }
        let y0 = up(a[1] - 0.5).max(0);
        let y1 = up(c[1] - 0.5).min(ROWS as i32);
        if y0 >= y1 { return; }
        let k = |p: [f32; 2], q: [f32; 2]| { let d = q[1] - p[1]; if d < 1e-6 { 0. } else { (q[0] - p[0]) / d } };
        let (ac, ab, bc) = (k(a, c), k(a, b), k(b, c));
        for y in y0..y1 {
            let yc = y as f32 + 0.5;
            let l = a[0] + (yc - a[1]) * ac;
            let r = if yc < b[1] { a[0] + (yc - a[1]) * ab } else { b[0] + (yc - b[1]) * bc };
            let (l, r) = if l < r { (l, r) } else { (r, l) };
            let (x0, x1) = (up(l - 0.5).max(0), up(r - 0.5).min(COLS as i32) - 1);
            if x1 < x0 { continue; }
            let (x0, x1) = (x0 as usize, x1 as usize);
            let row = &mut self.0[y as usize];
            let (w0, w1) = (x0 / 64, x1 / 64);
            let (lo, hi) = (!0u64 << (x0 % 64), !0u64 >> (63 - x1 % 64));
            if w0 == w1 { row[w0] |= lo & hi; } else { row[w0] |= lo; for w in &mut row[w0 + 1..w1] { *w = !0; } row[w1] |= hi; }
        }
    }
    pub fn iou(&self, o: &Bits) -> f32 {
        let (mut i, mut u) = (0, 0);
        for (a, b) in self.0.iter().zip(o.0.iter()) { for w in 0..WORDS { i += (a[w] & b[w]).count_ones(); u += (a[w] | b[w]).count_ones(); } }
        if u == 0 { 0. } else { i as f32 / u as f32 }
    }
    /// 4x4 칸마다 채워진 비율(0~1)
    fn pool(&self) -> Vec<f32> {
        let mut o = vec![0f32; GW * GH];
        for (y, r) in self.0.iter().enumerate() {
            for (w, word) in r.iter().enumerate() {
                if *word == 0 { continue; }
                for k in 0..16 { o[y / CELL * GW + w * 16 + k] += ((word >> (k * 4)) & 15).count_ones() as f32 / 16.; }
            }
        }
        o
    }
    pub fn get(&self, x: usize, y: usize) -> bool { self.0[y][x / 64] >> (x % 64) & 1 == 1 }
}

/// 윤곽 계산용으로 줄인 메시
pub struct Proxy { bones: Vec<(usize, Mat4)>, v: Vec<(Vec3, [(u16, f32); 3])>, t: Vec<[u32; 3]>, pub height: f32, parts: Vec<Part>, cull: bool }
/// 한 팔이나 한 다리처럼 따로 움직이는 부분
struct Part { bone: Vec<bool>, vert: Vec<u32>, tri: Vec<[u32; 3]>, rest: Vec<[u32; 3]> }
impl Proxy {
    pub fn new(rig: &Rig, skins: &[Skin], prims: &[Prim], weapon: &[Prim], detail: f32) -> Res<Proxy> {
        let rest = skin_verts(rig, skins, prims, &rig.rest);
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for p in rest.iter().flatten() { lo = lo.min(p.y); hi = hi.max(p.y); }
        if hi <= lo { return Err("윤곽을 맞추려면 메시가 있는 모델이 필요합니다".into()); }
        let cell = (hi - lo) * detail;
        let mut o = Proxy { bones: vec![], v: vec![], t: vec![], height: hi - lo, parts: vec![], cull: false };
        let mut bid: HashMap<(usize, usize), u16> = HashMap::new();
        let mut seen: HashMap<(u16, [i32; 3]), u32> = HashMap::new();
        let mut tris = std::collections::HashSet::new();
        let sets = prims.iter().zip(rest.iter().map(Some)).chain(weapon.iter().map(|p| (p, None)));
        for (p, rv) in sets {
            let mut map = Vec::with_capacity(p.pos.len());
            for (i, x) in p.pos.iter().enumerate() {
                let mut w: Vec<(u16, f32)> = match (rv, p.skin) {
                    (Some(_), Some(s)) => (0..4).filter(|k| p.weights[i][*k] > 0.05).filter_map(|k| {
                        let j = p.joints[i][k] as usize;
                        let node = *skins[s].joints.get(j)?;
                        let id = *bid.entry((s, j)).or_insert_with(|| { o.bones.push((node, skins[s].ibm[j])); o.bones.len() as u16 - 1 });
                        Some((id, p.weights[i][k]))
                    }).collect(),
                    (Some(_), None) => vec![(*bid.entry((usize::MAX, p.node)).or_insert_with(|| { o.bones.push((p.node, Mat4::IDENTITY)); o.bones.len() as u16 - 1 }), 1.)],
                    (None, _) => { let Some(b) = rig.weapon_bone else { break }; vec![(*bid.entry((usize::MAX, b)).or_insert_with(|| { o.bones.push((b, Mat4::IDENTITY)); o.bones.len() as u16 - 1 }), 1.)] }
                };
                w.sort_by(|a, b| b.1.total_cmp(&a.1));
                w.truncate(3);
                let s: f32 = w.iter().map(|x| x.1).sum();
                if w.is_empty() { w.push((0, 1.)); } else { for x in &mut w { x.1 /= s; } }
                let q = rv.map_or(*x, |r| r[i]);
                // 얇은 무기는 줄이지 않는다.
                let k = if rv.is_some() { (w[0].0, (q / cell).round().as_ivec3().to_array()) } else { (u16::MAX, [o.v.len() as i32, 0, 0]) };
                let n = o.v.len() as u32;
                let id = *seen.entry(k).or_insert(n);
                if id == n { let mut a = [(0u16, 0f32); 3]; for (c, x) in w.iter().enumerate() { a[c] = *x; } o.v.push((*x, a)); }
                map.push(id);
            }
            if map.len() < p.pos.len() { continue; }
            for t in p.idx.chunks_exact(3) {
                let t = [t[0], t[1], t[2]].map(|i| map[i as usize]);
                if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] { continue; }
                let mut k = t;
                k.sort_unstable();
                if tris.insert(k) { o.t.push(t); }
            }
        }
        // 닫힌 메시는 앞면만 그려도 윤곽이 같다. 옷처럼 뚫린 메시도 있으므로 직접 비교해 보고 정한다.
        let v = o.verts(&rig.rest);
        o.cull = (0..6).all(|k| {
            let c = Cam { yaw: k as f32 * 0.55, pitch: 0.12, inv: 0., f: BODY * 0.8 / o.height, cx: COLS as f32 / 2., cy: ROWS as f32 - 20., piv: lo };
            let (mut a, mut b) = (Bits::new(), Bits::new());
            add(&o.t, false, &v, &c, [0.; 2], &mut a);
            add(&o.t, true, &v, &c, [0.; 2], &mut b);
            a.iou(&b) > 0.993
        });
        let top = |r: Role, s: usize| rig.get(r, s);
        let roots = [top(Role::Clav, 0).or(top(Role::UpArm, 0)), top(Role::Clav, 1).or(top(Role::UpArm, 1)), top(Role::Thigh, 0), top(Role::Thigh, 1), rig.chain[&Role::Neck].first().copied().or(top(Role::Head, 2)), rig.chain[&Role::Tail].first().copied()];
        for (g, root) in roots.into_iter().enumerate() {
            let bone: Vec<bool> = o.bones.iter().map(|(n, _)| root.is_some_and(|r| *n == r || rig.under(*n, r)) || (g == 1 && !rig.quad && rig.weapon != Weapon::None && root.is_some() && [top(Role::Clav, 0).or(top(Role::UpArm, 0))].iter().flatten().any(|r| n == r || rig.under(*n, *r)))).collect();
            let hit: Vec<bool> = o.v.iter().map(|(_, w)| w.iter().any(|(b, w)| *w > 0. && bone[*b as usize])).collect();
            let (tri, rest): (Vec<[u32; 3]>, Vec<[u32; 3]>) = o.t.iter().partition(|t| t.iter().any(|i| hit[*i as usize]));
            let mut need = vec![false; o.v.len()];
            for t in &tri { for i in t { need[*i as usize] = true; } }
            o.parts.push(Part { bone, vert: (0..o.v.len() as u32).filter(|i| need[*i as usize]).collect(), tri, rest });
        }
        Ok(o)
    }
    pub fn size(&self) -> String { format!("점 {} 면 {} 앞면만 {}", self.v.len(), self.t.len(), self.cull) }
    fn mats(&self, p: &Posed) -> Vec<Affine3A> { self.bones.iter().map(|(n, i)| Affine3A::from_mat4(p.m[*n] * *i)).collect() }
    fn skin(&self, m: &[Affine3A], i: usize) -> Vec3 {
        let (x, w) = &self.v[i];
        let x = Vec3A::from(*x);
        let mut o = m[w[0].0 as usize].transform_point3a(x) * w[0].1;
        for (b, w) in &w[1..] { if *w > 0. { o += m[*b as usize].transform_point3a(x) * *w; } }
        o.into()
    }
    pub fn verts(&self, p: &Posed) -> Vec<Vec3> { let m = self.mats(p); (0..self.v.len()).map(|i| self.skin(&m, i)).collect() }
}

/// yaw 0은 정면, 90은 캐릭터의 왼쪽에서 본 모습(라디안으로 저장)
#[derive(Clone, Copy, Debug)]
pub struct Cam { pub yaw: f32, pub pitch: f32, pub inv: f32, pub f: f32, pub cx: f32, pub cy: f32, pub piv: f32 }
impl Cam {
    pub fn project(&self, v: Vec3) -> Vec3 { self.lens()(v) }
    /// 각도 계산을 미리 해 둔 투영 함수
    #[inline(always)]
    pub fn lens(&self) -> impl Fn(Vec3) -> Vec3 {
        let (c, (sn, cs), (sp, cp)) = (*self, self.yaw.sin_cos(), self.pitch.sin_cos());
        move |v| {
            let y = v.y - c.piv;
            let (x, d) = (v.x * cs - v.z * sn, v.x * sn + v.z * cs);
            let (y, d) = (y * cp - d * sp, y * sp + d * cp);
            let k = c.f / (1. - d * c.inv).max(0.2);
            Vec3::new(c.cx + x * k, c.cy - y * k, d)
        }
    }
}

/// 한 카메라의 작업용 윤곽. 창의 왼쪽 위 좌표를 함께 저장한다.
#[derive(Clone)]
pub struct View { pub scale: f32, pub name: String, pub cam: Cam, pub bits: Vec<Bits>, pub org: Vec<[f32; 2]>, bbox: Vec<[f32; 4]>, area: Vec<f32>, pub shift: i32, pub weight: Vec<f32>, pub used: bool, grid: Vec<Vec<f32>>, away: Vec<Vec<f32>> }

pub struct Input { pub name: String, pub masks: Vec<Mask>, pub yaw: Option<f32>, pub pitch: f32, pub distance: Option<f32>, pub shift: Option<i32> }

fn bbox(m: &Mask) -> Option<[f32; 4]> {
    let (mut a, mut b, mut c, mut d) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..m.h { for x in 0..m.w { if m.on(y * m.w + x) { a = a.min(x); b = b.min(y); c = c.max(x + 1); d = d.max(y + 1); } } }
    (c > 0).then_some([a as f32, b as f32, c as f32, d as f32])
}

fn view(i: &Input, h: f32, body: f32) -> View {
    let bb: Vec<Option<[f32; 4]>> = i.masks.iter().map(bbox).collect();
    let mut hs: Vec<f32> = bb.iter().flatten().map(|b| b[3] - b[1]).collect();
    hs.sort_by(f32::total_cmp);
    let mut ws: Vec<f32> = bb.iter().flatten().map(|b| b[2] - b[0]).collect();
    ws.sort_by(f32::total_cmp);
    let q = |v: &[f32]| v[(v.len() * 9 / 10).min(v.len() - 1)];
    // 4족처럼 옆으로 긴 몸도 창 안에 들어오게 한다.
    let k = (body / q(&hs).max(4.)).min((body * 1.38).min(COLS as f32 - 32.) / q(&ws).max(4.));
    let tall = q(&hs) * k;
    let mut v = View { scale: k, name: i.name.clone(), cam: Cam { yaw: i.yaw.unwrap_or(0.).to_radians(), pitch: i.pitch.to_radians(), inv: 1. / i.distance.unwrap_or(4.5 * h), f: tall / h, cx: 0., cy: 0., piv: 0. }, bits: vec![], org: vec![], bbox: vec![], area: vec![], shift: 0, weight: vec![], used: true, grid: vec![], away: vec![] };
    let mut last = [0., 0., 1., 1.];
    for (m, b) in i.masks.iter().zip(&bb) {
        let b = b.unwrap_or(last);
        last = b;
        let s = b.map(|x| x * k);
        let org = [((s[0] + s[2]) / 2. - COLS as f32 / 2.).round(), ((s[1] + s[3]) / 2. - ROWS as f32 / 2.).round()];
        let mut o = Bits::new();
        let mut n = 0;
        for y in 0..ROWS { for x in 0..COLS {
            // 이웃 네 점을 섞어 경계를 부드럽게 옮긴다.
            let (u, w) = ((org[0] + x as f32 + 0.5) / k - 0.5, (org[1] + y as f32 + 0.5) / k - 0.5);
            let (iu, iw) = (u.floor(), w.floor());
            let g = |a: f32, b: f32| (a >= 0. && b >= 0. && (a as usize) < m.w && (b as usize) < m.h && m.on(b as usize * m.w + a as usize)) as u8 as f32;
            let (fu, fw) = (u - iu, w - iw);
            let q = (g(iu, iw) * (1. - fu) + g(iu + 1., iw) * fu) * (1. - fw) + (g(iu, iw + 1.) * (1. - fu) + g(iu + 1., iw + 1.) * fu) * fw;
            if q >= 0.5 { o.0[y][x / 64] |= 1 << (x % 64); n += 1; }
        } }
        let p = o.pool();
        v.away.push(distance(&p, GW, GH));
        v.grid.push(p);
        v.bits.push(o);
        v.org.push(org);
        v.bbox.push(s);
        v.area.push(n as f32);
    }
    let med = |x: Vec<f32>| { let mut x = x; x.sort_by(f32::total_cmp); x[x.len() / 2] };
    let n = v.bits.len();
    // 앞뒤 프레임과 크게 다른 윤곽(카메라가 튄 순간)은 빼 둔다.
    v.weight = (0..n).map(|f| {
        let r = f.saturating_sub(5)..(f + 6).min(n);
        let c = |i: usize| (v.bbox[i][0] + v.bbox[i][2]) / 2.;
        let cy = |i: usize| (v.bbox[i][1] + v.bbox[i][3]) / 2.;
        let a = v.area[f] / med(v.area[r.clone()].to_vec()).max(1.);
        let jump = (c(f) - med(r.clone().map(c).collect())).abs().max((cy(f) - med(r.map(cy).collect())).abs());
        if bb[f].is_none() || !(0.55..1.8).contains(&a) || jump > 0.35 * body { 0. } else { 1. }
    }).collect();
    v
}

fn draw(px: &Proxy, vs: &[Vec3], cam: &Cam, org: [f32; 2], o: &mut Bits) {
    o.clear();
    add(&px.t, px.cull, vs, cam, org, o);
}
fn add(tri: &[[u32; 3]], cull: bool, vs: &[Vec3], cam: &Cam, org: [f32; 2], o: &mut Bits) {
    let l = cam.lens();
    let q: Vec<[f32; 2]> = vs.iter().map(|v| { let p = l(*v); [p.x - org[0], p.y - org[1]] }).collect();
    for t in tri { o.tri(t.map(|i| q[i as usize]), cull); }
}

/// 조절할 값의 목록: (칸, 성분, 한 번에 움직이는 크기, 최소, 최대)
type Knob = (usize, usize, f32, f32, f32);
fn knobs(rig: &Rig) -> Vec<Knob> {
    let mut k = vec![];
    let mut add = |s: usize, c: &[usize], d: f32, lo: f32, hi: f32| for c in c { k.push((s, *c, d, lo, hi)); };
    add(HIPS, &[0, 2], 0.03, -50., 50.);
    add(HIPS, &[1], 0.03, -1., 1.5);
    add(HIPS_R, &[0, 1, 2], 0.05, -14., 14.);
    add(CHEST_R, &[0], 0.06, -0.8, 1.5);
    add(CHEST_R, &[1, 2], 0.06, -1.1, 1.1);
    add(HEAD_R, &[0, 1], 0.1, -14., 14.);
    if rig.quad {
        for f in 0..4 { add(FOOT + f, &[0, 2], 0.04, -50., 50.); add(FOOT + f, &[1], 0.04, -0.15, 2.); add(FOOT_R + f, &[0], 0.12, -0.6, 1.4); }
        add(TAIL, &[0, 1], 0.12, -1.6, 1.6);
    } else {
        for s in 0..2 {
            add(HAND + s, &[0, 1, 2], 0.05, -1., 1.);
            add(POLE + s, &[0, 1, 2], 0.25, -1.5, 1.5);
            add(FOOT + s, &[0, 2], 0.03, -50., 50.);
            add(FOOT + s, &[1], 0.03, -0.15, 2.);
            add(FOOT_R + s, &[0], 0.12, -0.7, 1.3);
            add(FOOT_R + s, &[1], 0.12, -14., 14.);
        }
        if rig.weapon_bone.is_some() { add(WDIR, &[0, 1, 2], 0.08, -1.5, 1.5); }
    }
    k
}

struct Ctx<'a> { rig: &'a Rig, px: &'a Proxy, knobs: Vec<Knob>, part: Vec<Option<usize>>, tries: [Vec<[Vec3; 2]>; 4] }
/// 팔다리마다 시험해 볼 서로 다른 자세. 왼쪽과 오른쪽의 자세를 함께 쓴다.
fn tries(rig: &Rig, lib: &[Seed]) -> [Vec<[Vec3; 2]>; 4] {
    let mut o: [Vec<[Vec3; 2]>; 4] = Default::default();
    let mut put = |g: usize, a: Vec3, b: Vec3, d: f32| if o[g].iter().all(|t| t[0].distance(a) + 0.1 * t[1].distance(b) > d) { o[g].push([a, b]); };
    let mir = |v: Vec3| Vec3::new(-v.x, v.y, v.z);
    let turn = |v: Vec3| Vec3::new(v.x, -v.y, -v.z);
    if !rig.quad {
        // 팔: 어깨를 중심으로 고르게 퍼진 손 위치
        for len in [0.95, 0.7, 0.45] { for a in 0..5 { for b in 0..8 {
            let (e, y) = (-75f32 + 38. * a as f32, 45. * b as f32);
            let (se, ce) = e.to_radians().sin_cos();
            let (sy, cy) = y.to_radians().sin_cos();
            let h = Vec3::new(ce * sy, se, ce * cy) * len;
            if h.z < -0.6 || h.x < -0.6 { continue; }
            for g in 0..2 { put(g, h, Vec3::new(0.5, -0.8, -0.4), 0.2); }
        } } }
    }
    // 다리: 앞뒤, 좌우, 높이를 바꾼 발 위치
    for y in [0., 0.14, 0.32] { for z in -4..=4 { for x in [0., -0.18, 0.18] {
        let z = z as f32 * 0.17;
        if (x != 0. && z.abs() > 0.4) || (y > 0.2 && x != 0.) { continue; }
        for g in 0..4 { if g > 1 || rig.quad { put(g, Vec3::new(x, y, z), Vec3::new(if y > 0. && z < 0. { 0.5 } else { 0. }, 0., 0.), 0.1); } }
    } } }
    for l in lib {
        let p = &l.pose;
        for s in 0..2 {
            if !rig.quad { for g in 0..2 { put(g, p[HAND + s], p[POLE + s], 0.2); } }
            for (row, g) in if rig.quad { vec![(0, 2), (2, 0)] } else { vec![(0, 2)] } {
                put(g + s, p[FOOT + row + s], p[FOOT_R + row + s], 0.12);
                put(g + 1 - s, mir(p[FOOT + row + s]), turn(p[FOOT_R + row + s]), 0.12);
            }
        }
    }
    for t in &mut o {
        for i in 0..t.len().min(28) {
            let k = (i..t.len()).max_by(|a, b| { let d = |k: usize| t[..i].iter().map(|x| x[0].distance(t[k][0])).fold(9., f32::min); d(*a).total_cmp(&d(*b)) }).unwrap();
            t.swap(i, k);
        }
    }
    o
}
const TRUNK: [(usize, usize, [f32; 4]); 8] = [(HIPS, 2, [-0.24, -0.1, 0.1, 0.24]), (HIPS, 0, [-0.24, -0.1, 0.1, 0.24]), (HIPS_R, 1, [-0.7, -0.35, 0.35, 0.7]), (CHEST_R, 1, [-0.7, -0.35, 0.35, 0.7]), (HIPS, 1, [-0.24, -0.12, -0.06, 0.08]), (HIPS_R, 0, [-0.35, -0.17, 0.17, 0.35]), (CHEST_R, 0, [-0.35, -0.17, 0.17, 0.35]), (HEAD_R, 1, [-0.7, -0.35, 0.35, 0.7])];
/// 값 하나가 움직이는 부분. 온몸이 움직이면 None이다.
fn part_of(rig: &Rig, s: usize) -> Option<usize> {
    match s {
        HEAD_R => Some(4),
        TAIL => Some(5),
        WDIR => Some(1),
        _ if s == HAND || s == POLE => Some(0),
        _ if s == HAND + 1 || s == POLE + 1 => Some(1),
        _ if (FOOT..FOOT + 4).contains(&s) || (FOOT_R..FOOT_R + 4).contains(&s) => { let k = (s - FOOT) % 4; Some(if k < 2 { k + 2 } else { k - 2 }).filter(|_| k < 2 || rig.quad) }
        _ => None,
    }
}
thread_local! { static SCRATCH: std::cell::RefCell<Vec<[f32; 2]>> = const { std::cell::RefCell::new(vec![]) }; }
fn add_part(part: &Part, cull: bool, vs: &[Vec3], cam: &Cam, org: [f32; 2], o: &mut Bits) {
    let l = cam.lens();
    SCRATCH.with_borrow_mut(|q| {
        q.resize(vs.len().max(q.len()), [0.; 2]);
        for i in &part.vert { let p = l(vs[*i as usize]); q[*i as usize] = [p.x - org[0], p.y - org[1]]; }
        for t in &part.tri { o.tri(t.map(|i| q[i as usize]), cull); }
    });
}

impl Ctx<'_> {
    fn residual(&self, p: &Pose, vs: &[&View], f: usize, out: &mut Vec<f32>, tmp: &mut Bits) {
        out.clear();
        let v = self.px.verts(&self.rig.apply(p));
        for w in vs { w.residual(self.px, &v, &w.cam, f, out, tmp); }
    }
    fn iou(&self, p: &Pose, v: &View, f: usize, tmp: &mut Bits) -> f32 {
        let g = v.at(f).unwrap();
        draw(self.px, &self.px.verts(&self.rig.apply(p)), &v.cam, v.org[g], tmp);
        tmp.iou(&v.bits[g])
    }

    /// 움직이지 않는 부분은 한 번만 그려 두고 겹쳐 쓴다.
    fn still(&self, g: &Part, base: &[Vec3], vs: &[&View], f: usize) -> Vec<Bits> {
        if g.tri.is_empty() { return vec![]; }
        vs.iter().filter(|v| v.on(f)).map(|v| { let mut b = Bits::new(); add(&g.rest, self.px.cull, base, &v.cam, v.org[v.at(f).unwrap()], &mut b); b }).collect()
    }
    /// 팔다리 하나만 움직였을 때의 윤곽 차이
    #[allow(clippy::too_many_arguments)]
    fn limb(&self, q: &Pose, g: usize, from: &Posed, base: &[Vec3], moved: &mut [Vec3], still: &[Bits], vs: &[&View], f: usize, out: &mut Vec<f32>, tmp: &mut Bits) {
        let part = &self.px.parts[g];
        let m = self.px.mats(&if g < 4 { self.rig.apply_limb(from, q, g) } else { self.rig.apply(q) });
        for i in &part.vert { let i = *i as usize; moved[i] = if self.px.v[i].1.iter().any(|(b, w)| *w > 0. && part.bone[*b as usize]) { self.px.skin(&m, i) } else { base[i] }; }
        out.clear();
        for (v, st) in vs.iter().filter(|v| v.on(f)).zip(still) {
            tmp.0.copy_from_slice(&st.0[..]);
            let at = v.at(f).unwrap();
            add_part(part, self.px.cull, moved, &v.cam, v.org[at], tmp);
            v.differ(tmp, at, out);
        }
    }

    /// 팔다리를 하나씩 여러 자세로 바꿔 보고 윤곽에 가장 잘 맞는 것을 고른다. 엉뚱한 자세에 갇히는 것을 막는다.
    fn search(&self, p: Pose, near: Option<&Pose>, vs: &[&View], f: usize, tmp: &mut Bits) -> Pose {
        self.sweep(p, near, vs, f, tmp)
    }
    fn sweep(&self, mut p: Pose, near: Option<&Pose>, vs: &[&View], f: usize, tmp: &mut Bits) -> Pose {
        let (mut r, mut best) = (vec![], 0f32);
        // 몸통을 먼저 돌리고 굽혀 본다.
        self.residual(&p, vs, f, &mut r, tmp);
        let mut body = dot(&r, &r) * 0.97;
        for (s, c, ds) in TRUNK { for d in ds {
            let mut q = p;
            q[s][c] += d;
            self.residual(&q, vs, f, &mut r, tmp);
            let e = dot(&r, &r);
            if e < body { body = e; p = q; }
        } }
        // 좌우 다리가 뒤바뀐 경우를 확인한다. 옆에서 보면 구분하기 어렵다.
        for k in if self.rig.quad { vec![0, 2] } else { vec![0] } {
            let mut q = p;
            let bone = |s: usize| if k == 0 { self.rig.b(Role::Foot, s) } else { self.rig.b(Role::Hand, s) };
            let d = self.rig.rest.p(bone(1)) - self.rig.rest.p(bone(0));
            let d = Vec3::new(d.x, 0., d.z) / self.rig.h;
            q[FOOT + k] = p[FOOT + k + 1] + d;
            q[FOOT + k + 1] = p[FOOT + k] - d;
            q[FOOT_R + k] = p[FOOT_R + k + 1];
            q[FOOT_R + k + 1] = p[FOOT_R + k];
            self.residual(&q, vs, f, &mut r, tmp);
            let e = dot(&r, &r);
            if e < body { body = e; p = q; }
        }
        for g in 0..4 {
            if self.px.parts[g].tri.is_empty() { continue; }
            let from = self.rig.apply(&p);
            let base = self.px.verts(&from);
            let still = self.still(&self.px.parts[g], &base, vs, f);
            let mut moved = base.clone();
            let slots: Vec<usize> = if self.rig.quad { let k = if g < 2 { g + 2 } else { g - 2 }; vec![FOOT + k, FOOT_R + k] } else if g < 2 { vec![HAND + g, POLE + g] } else { vec![FOOT + g - 2, FOOT_R + g - 2] };
            if !self.rig.quad && g == 0 && p[HOLD].x > 0.5 { continue; }
            let c = Vec3::new(p[HIPS].x, 0., p[HIPS].z);
            let mut cost = |q: &Pose, r: &mut Vec<f32>, tmp: &mut Bits| {
                self.limb(q, g, &from, &base, &mut moved, &still, vs, f, r, tmp);
                let far = near.map_or(0., |n| slots.iter().step_by(2).map(|s| (q[*s] - n[*s]).length_squared()).sum::<f32>());
                dot(r, r) + 6. * far
            };
            best = cost(&p, &mut r, tmp) * 0.97;
            let put = |t: &[Vec3; 2]| { let mut q = p; for (s, v) in slots.iter().zip(t) { q[*s] = *v + if (FOOT..FOOT + 4).contains(s) { c } else { Vec3::ZERO }; } q };
            // 넓게 퍼진 몇 개를 먼저 보고, 좋은 것 근처만 자세히 본다.
            let all = &self.tries[g];
            let wide = all.len().min(28);
            let mut seen: Vec<(f32, usize)> = (0..wide).map(|i| (cost(&put(&all[i]), &mut r, tmp), i)).collect();
            seen.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut near: Vec<(f32, usize)> = (wide..all.len()).map(|i| (seen.iter().take(2).map(|s| all[s.1][0].distance(all[i][0])).fold(9., f32::min), i)).collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, i) in near.into_iter().take(14) { seen.push((cost(&put(&all[i]), &mut r, tmp), i)); }
            let top = seen.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((e, i)) = top { if e < best { best = e; p = put(&all[i]); } }
        }
        let _ = best;
        p
    }

    /// 값마다 한 단위 움직였을 때 윤곽 차이가 어떻게 변하는지 구한다.
    fn jacobian(&self, p: &Pose, r: &[f32], vs: &[&View], f: usize, jac: &mut Vec<Vec<f32>>) {
        jac.resize(self.knobs.len(), vec![]);
        let (mut r2, mut tmp) = (vec![], Bits::new());
        let from = self.rig.apply(p);
        let base = self.px.verts(&from);
        let still: Vec<Vec<Bits>> = self.px.parts.iter().map(|g| self.still(g, &base, vs, f)).collect();
        let mut moved = base.clone();
        for (i, (s, c, d, _, hi)) in self.knobs.iter().enumerate() {
            let mut q = *p;
            let g = if q[*s][*c] + d > *hi { -1. } else { 1. };
            q[*s][*c] += d * g;
            match self.part[i] {
                Some(g) => self.limb(&q, g, &from, &base, &mut moved, &still[g], vs, f, &mut r2, &mut tmp),
                None => self.residual(&q, vs, f, &mut r2, &mut tmp),
            }
            jac[i].clear();
            jac[i].extend(r2.iter().zip(r).map(|(a, b)| (a - b) * g));
        }
    }

    /// 카메라와 여러 프레임의 자세를 한꺼번에 푼다. 크기와 위치를 따로 풀 때처럼 서로 발목을 잡지 않는다.
    /// 자세 쪽 미지수를 먼저 없애고(슈어 보수) 카메라만의 작은 식을 푼다. 남은 오차의 합을 돌려준다.
    #[allow(clippy::too_many_arguments)]
    fn bundle(&self, poses: &mut [Pose], frames: &[usize], vs: &mut [View], homes: &[Cam], far: &[bool], turn: f64, iters: usize) -> f32 {
        const K: usize = 6;
        const PULL: f32 = 0.02;
        let m = vs.len();
        let n = self.knobs.len();
        let h = self.px.height;
        let anchor: Vec<Pose> = frames.iter().map(|f| poses[*f]).collect();
        let step = |c: &Cam| [0.03, 0.02, c.f * 0.012, 1.2, 1.2, 0.03 / h];
        let shift = |c: &Cam, home: &Cam, x: &[f64]| {
            let s = step(home);
            let g = |i: usize| (x[i].clamp(-4., 4.) as f32) * s[i];
            Cam { yaw: (c.yaw + g(0)).clamp(home.yaw - 0.35, home.yaw + 0.35), pitch: (c.pitch + g(1)).clamp(home.pitch - 0.2, home.pitch + 0.2), f: (c.f + g(2)).clamp(home.f * 0.6, home.f * 1.6), cx: c.cx + g(3), cy: c.cy + g(4), inv: (c.inv + g(5)).clamp(0., 0.6 / h), ..*c }
        };
        // 작업 파일에 적힌 방향과 거리에서 멀어질수록 벌점을 준다.
        let hold = |k: usize, i: usize| -> f64 { match i { 0 | 1 => turn, 5 => if far[k] { 1e7 } else { 0.5 }, _ => 0. } };
        let off = |c: &Cam, home: &Cam, i: usize| -> f64 { let s = step(home); (match i { 0 => c.yaw - home.yaw, 1 => c.pitch - home.pitch, 5 => c.inv - home.inv, _ => 0. } / s[i]) as f64 };
        let total = |vs: &[View], ps: &[Pose]| -> f64 {
            let refs: Vec<&View> = vs.iter().collect();
            let e: f32 = self.par(frames.len(), |i| { let (mut o, mut t) = (vec![], Bits::new()); self.residual(&ps[i], &refs, frames[i], &mut o, &mut t); dot(&o, &o) + self.knobs.iter().map(|(s, c, d, ..)| PULL * ((ps[i][*s][*c] - anchor[i][*s][*c]) / d).powi(2)).sum::<f32>() }).iter().sum();
            e as f64 + (0..m).filter(|k| vs[*k].used).map(|k| (0..K).map(|i| hold(k, i) * off(&vs[k].cam, &homes[k], i).powi(2)).sum::<f64>()).sum::<f64>()
        };
        let mut now: Vec<Pose> = frames.iter().map(|f| poses[*f]).collect();
        let mut cost = total(vs, &now);
        let mut mu = 0.02;
        for _ in 0..iters {
            struct Block { a: Vec<f64>, b: Vec<f64>, w: Vec<f64>, c: Vec<f64>, g: Vec<f64> }
            let blocks: Vec<Block> = {
                let refs: Vec<&View> = vs.iter().collect();
                self.par(frames.len(), |i| {
                    let f = frames[i];
                    let (mut r, mut r2, mut t, mut jac) = (vec![], vec![], Bits::new(), vec![]);
                    self.residual(&now[i], &refs, f, &mut r, &mut t);
                    self.jacobian(&now[i], &r, &refs, f, &mut jac);
                    let mut o = Block { a: vec![0.; n * n], b: vec![0.; n], w: vec![0.; n * m * K], c: vec![0.; m * K * K], g: vec![0.; m * K] };
                    for x in 0..n {
                        for y in x..n { let v = dot(&jac[x], &jac[y]) as f64; o.a[x * n + y] = v; o.a[y * n + x] = v; }
                        let (s, c, d, ..) = self.knobs[x];
                        o.a[x * n + x] += PULL as f64;
                        o.b[x] = -(dot(&jac[x], &r) + PULL * (now[i][s][c] - anchor[i][s][c]) / d) as f64;
                    }
                    let verts = self.px.verts(&self.rig.apply(&now[i]));
                    let on: Vec<usize> = (0..m).filter(|k| refs[*k].on(f)).collect();
                    let mut from = 0;
                    for k in &on {
                        let [x0, y0, x1, y1] = refs[*k].area_of(refs[*k].at(f).unwrap());
                        let len = (x1 - x0) * (y1 - y0) + (x1 - x0) / 4 * ((y1 - y0) / 4) + 1;
                        let part = from..from + len;
                        from += len;
                        let js: Vec<Vec<f32>> = (0..K).map(|e| { let mut x = [0f64; K]; x[e] = 1.; r2.clear(); refs[*k].residual(self.px, &verts, &shift(&refs[*k].cam, &homes[*k], &x), f, &mut r2, &mut t); r2.iter().zip(&r[part.clone()]).map(|(a, b)| a - b).collect() }).collect();
                        for e in 0..K {
                            for z in 0..K { o.c[(k * K + e) * K + z] = dot(&js[e], &js[z]) as f64; }
                            o.g[k * K + e] = -dot(&js[e], &r[part.clone()]) as f64;
                            for x in 0..n { o.w[x * m * K + k * K + e] = dot(&jac[x][part.clone()], &js[e]) as f64; }
                        }
                    }
                    o
                })
            };
            let mut better = false;
            for _ in 0..4 {
                let z = m * K;
                // 프레임마다 자세 미지수를 없앤다.
                let part: Vec<(Vec<f64>, Vec<f64>, Vec<f64>)> = self.par(blocks.len(), |i| {
                    let o = &blocks[i];
                    let mut l = o.a.clone();
                    for x in 0..n { l[x * n + x] += mu * (o.a[x * n + x] + 0.5) + 1e-6; }
                    factor(&mut l, n);
                    let mut y = o.b.clone();
                    forward(&l, &mut y, n);
                    let mut w = vec![0.; n * z];
                    for e in 0..z { let mut col: Vec<f64> = (0..n).map(|x| o.w[x * z + e]).collect(); forward(&l, &mut col, n); for x in 0..n { w[x * z + e] = col[x]; } }
                    (l, y, w)
                });
                let mut s = vec![0f64; z * z];
                let mut g = vec![0f64; z];
                for (o, (_, y, w)) in blocks.iter().zip(&part) {
                    for a in 0..z {
                        g[a] += o.g[a];
                        let k = a / K;
                        for e in 0..K { s[a * z + k * K + e] += o.c[a * K + e]; }
                        for x in 0..n { let v = w[x * z + a]; if v == 0. { continue; } g[a] -= v * y[x]; for b in 0..z { s[a * z + b] -= v * w[x * z + b]; } }
                    }
                }
                for a in 0..z { let (k, i) = (a / K, a % K); let v = hold(k, i); g[a] -= v * off(&vs[k].cam, &homes[k], i); s[a * z + a] += v + mu * s[a * z + a].abs() + 1e-3; }
                let x = chol(&mut s, &g, z);
                let old: Vec<Cam> = vs.iter().map(|v| v.cam).collect();
                for (k, v) in vs.iter_mut().enumerate() { if v.used { v.cam = shift(&old[k], &homes[k], &x[k * K..(k + 1) * K]); } }
                let next: Vec<Pose> = part.iter().zip(&now).map(|((l, y, w), p)| {
                    let mut u: Vec<f64> = (0..n).map(|r| y[r] - (0..z).map(|e| w[r * z + e] * x[e]).sum::<f64>()).collect();
                    backward(l, &mut u, n);
                    let mut q = *p;
                    for (i, (s, c, d, lo, hi)) in self.knobs.iter().enumerate() { q[*s][*c] = (q[*s][*c] + u[i].clamp(-5., 5.) as f32 * d).clamp(*lo, *hi); }
                    q
                }).collect();
                let e = total(vs, &next);
                if e < cost { better = cost - e > 0.003 * cost; cost = e; now = next; mu = (mu * 0.3f64).max(1e-4); break; }
                for (v, c) in vs.iter_mut().zip(old) { v.cam = c; }
                mu = mu * 6. + 1e-3;
            }
            if !better { break; }
        }
        for (f, p) in frames.iter().zip(now) { poses[*f] = p; }
        cost as f32
    }

    /// 한 프레임의 자세를 고친다. 앞뒤 프레임과의 연결(near)과 처음 자세(home)에서 너무 멀어지지 않게 한다.
    #[allow(clippy::too_many_arguments)]
    fn solve(&self, start: Pose, near: Option<(Pose, f32)>, home: &Pose, pull: f32, vs: &[&View], f: usize, iters: usize) -> (Pose, f32) {
        let k = &self.knobs;
        let n = k.len();
        let prior = |p: &Pose| -> f32 {
            k.iter().map(|(s, c, d, ..)| {
                let mut e = pull * ((p[*s][*c] - home[*s][*c]) / d).powi(2);
                if let Some((q, w)) = &near { e += w * ((p[*s][*c] - q[*s][*c]) / d).powi(2); }
                e
            }).sum()
        };
        let mut tmp = Bits::new();
        let (mut r, mut r2) = (vec![], vec![]);
        let mut p = start;
        self.residual(&p, vs, f, &mut r, &mut tmp);
        let mut cost = r.iter().map(|x| x * x).sum::<f32>() + prior(&p);
        let mut mu = 0.05f32;
        let mut jac: Vec<Vec<f32>> = vec![];
        for _ in 0..iters {
            self.jacobian(&p, &r, vs, f, &mut jac);
            let was = cost;
            let mut miss = 0;
            // 변화율을 새로 재는 일이 가장 느리므로, 한 번 잰 값을 조금씩 고쳐 가며(브로이든) 여러 걸음 간다.
            for _ in 0..6 {
                let mut a = vec![0f64; n * n];
                let mut b = vec![0f64; n];
                for i in 0..n {
                    for j in i..n { let v = dot(&jac[i], &jac[j]) as f64; a[i * n + j] = v; a[j * n + i] = v; }
                    let (s, c, d, ..) = k[i];
                    b[i] = -(dot(&jac[i], &r) + pull * (p[s][c] - home[s][c]) / d) as f64;
                    a[i * n + i] += pull as f64;
                    if let Some((q, w)) = &near { b[i] -= (w * (p[s][c] - q[s][c]) / d) as f64; a[i * n + i] += *w as f64; }
                }
                for i in 0..n { a[i * n + i] += mu as f64 * (a[i * n + i] + 0.5) + 1e-6; }
                let x = chol(&mut a, &b, n);
                let mut q = p;
                for (i, (s, c, d, lo, hi)) in k.iter().enumerate() { q[*s][*c] = (q[*s][*c] + x[i].clamp(-5., 5.) as f32 * d).clamp(*lo, *hi); }
                self.residual(&q, vs, f, &mut r2, &mut tmp);
                let e = dot(&r2, &r2) + prior(&q);
                let dx: Vec<f32> = k.iter().map(|(s, c, d, ..)| (q[*s][*c] - p[*s][*c]) / d).collect();
                let len = dot(&dx, &dx);
                if len > 1e-8 {
                    let mut miss: Vec<f32> = r2.iter().zip(&r).map(|(a, b)| a - b).collect();
                    for (j, x) in jac.iter().zip(&dx) { if *x != 0. { for (m, v) in miss.iter_mut().zip(j) { *m -= v * x; } } }
                    for (j, x) in jac.iter_mut().zip(&dx) { let w = x / len; if w != 0. { for (v, m) in j.iter_mut().zip(&miss) { *v += m * w; } } }
                }
                if e < cost {
                    let small = cost - e < 0.01 * cost;
                    p = q;
                    cost = e;
                    std::mem::swap(&mut r, &mut r2);
                    mu = (mu * 0.4).max(1e-3);
                    if small { break; }
                } else {
                    mu *= 5.;
                    miss += 1;
                    if miss > 2 || len <= 1e-8 { break; }
                }
            }
            if was - cost < 0.01 * was { break; }
        }
        (p, cost)
    }

    /// 프레임을 나눠 여러 코어에서 계산한다.
    fn par<T: Send, F: Fn(usize) -> T + Sync>(&self, n: usize, f: F) -> Vec<T> {
        let k = std::thread::available_parallelism().map_or(2, |x| x.get()).min(8);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut all: Vec<(usize, T)> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..k).map(|_| s.spawn(|| { let mut o = vec![]; loop { let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed); if i >= n { return o; } o.push((i, f(i))); } })).collect();
            hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
        });
        all.sort_by_key(|x| x.0);
        all.into_iter().map(|x| x.1).collect()
    }
}

impl View {
    /// 고른 프레임만 담은 복사본
    fn pick(&self, g: &Vec<usize>) -> View { View { scale: self.scale, name: String::new(), cam: self.cam, bits: g.iter().map(|g| self.bits[*g].clone()).collect(), org: g.iter().map(|g| self.org[*g]).collect(), bbox: g.iter().map(|g| self.bbox[*g]).collect(), area: g.iter().map(|g| self.area[*g]).collect(), shift: 0, weight: vec![1.; g.len()], used: true, grid: g.iter().map(|g| self.grid[*g].clone()).collect(), away: g.iter().map(|g| self.away[*g].clone()).collect() } }
    /// 기준 시각 f에 해당하는 이 카메라의 프레임 번호
    fn at(&self, f: usize) -> Option<usize> { let g = f as i32 + self.shift; (g >= 0 && (g as usize) < self.bits.len()).then_some(g as usize) }
    fn on(&self, f: usize) -> bool { self.used && self.at(f).is_some_and(|g| self.weight[g] > 0.) }
    fn residual(&self, px: &Proxy, vs: &[Vec3], cam: &Cam, f: usize, out: &mut Vec<f32>, tmp: &mut Bits) {
        if !self.on(f) { return; }
        let g = self.at(f).unwrap();
        draw(px, vs, cam, self.org[g], tmp);
        self.differ(tmp, g, out);
    }
    fn differ(&self, tmp: &Bits, g: usize, out: &mut Vec<f32>) {
        // 대상 주변의 칸만 본다. 그 밖으로 나간 부분은 넓이 하나로 센다.
        let [x0, y0, x1, y1] = self.area_of(g);
        let (gw, gh) = (x1 - x0, y1 - y0);
        let mut cell = [0f32; GW * GH];
        let mut lost = 0f32;
        let mut full = [0u64; GH];
        for y in 0..GH {
            let rows = &tmp.0[y * CELL..(y + 1) * CELL];
            let inside = (y0..y1).contains(&y);
            for w in 0..WORDS {
                let (mut acc, mut odd, mut any) = (0u64, 0u64, 0u64);
                for r in rows {
                    // 네 점씩 묶어 켜진 점의 수를 센다.
                    let mut v = r[w];
                    any |= v;
                    v = (v & 0x5555555555555555) + ((v >> 1) & 0x5555555555555555);
                    v = (v & 0x3333333333333333) + ((v >> 2) & 0x3333333333333333);
                    acc += v & 0x0f0f0f0f0f0f0f0f;
                    odd += (v >> 4) & 0x0f0f0f0f0f0f0f0f;
                }
                if any == 0 { continue; }
                for k in 0..16 {
                    let x = w * 16 + k;
                    let n = ((if k % 2 == 0 { acc } else { odd }) >> (k / 2 * 8)) as u8 as f32 / 16.;
                    if inside && x >= x0 && x < x1 { cell[(y - y0) * gw + x - x0] = n; if n > 0.25 { full[y - y0] |= 1 << (x - x0); } } else { lost += n; }
                }
            }
        }
        // 어긋난 칸은 상대 윤곽에서 멀수록 크게 센다. 멀리 떨어진 팔다리도 제자리로 끌려온다.
        let rings = rings(&full[..gh]);
        let (goal, away) = (&self.grid[g], &self.away[g]);
        let at = out.len();
        out.resize(at + gw / 4 * (gh / 4) + gw * gh, 0.);
        let (sum, fine) = out[at..].split_at_mut(gw / 4 * (gh / 4));
        for y in 0..gh {
            let q = (y + y0) * GW + x0;
            let row = &mut sum[y / 4 * (gw / 4)..(y / 4 + 1) * (gw / 4)];
            let it = fine[y * gw..(y + 1) * gw].iter_mut().zip(&cell[y * gw..(y + 1) * gw]).zip(goal[q..q + gw].iter().zip(&away[q..q + gw]));
            for (x, ((o, c), (g, a))) in it.enumerate() {
                let d = c - g;
                if d == 0. { continue; }
                let d = d * if d > 0. { *a } else { WEIGHT[(0..STEPS).find(|k| rings[*k][y] >> x & 1 == 1).unwrap_or(STEPS)] };
                *o = d;
                row[x / 4] += d * COARSE;
            }
        }
        out.push(lost);
    }
    fn area_of(&self, g: usize) -> [usize; 4] {
        let (b, o) = (self.bbox[g], self.org[g]);
        let lo = |v: f32| ((v / CELL as f32 - 6.).max(0.) as usize) / 4 * 4;
        let hi = |v: f32, n: usize| (((v / CELL as f32 + 6.).max(4.) as usize).div_ceil(4) * 4).min(n);
        [lo(b[0] - o[0]), lo(b[1] - o[1]), hi(b[2] - o[0], GW), hi(b[3] - o[1], GH)]
    }
}

const COARSE: f32 = 0.2;
const STEPS: usize = 7;
/// 칸 단위 거리에 따른 가중치(1 + 3 x 거리의 제곱근). 붙어 있으면 1이다.
const WEIGHT: [f32; STEPS + 1] = [1., 1., 2., 2.646, 3.162, 3.606, 4., 4.359];
/// 채워진 칸을 한 칸씩 넓혀 간다. rings[k]는 k칸 안에 있는 칸들이다.
fn rings(full: &[u64]) -> [[u64; GH]; STEPS] {
    let mut o = [[0u64; GH]; STEPS];
    let h = full.len();
    o[0][..h].copy_from_slice(full);
    for k in 1..STEPS {
        let (a, b) = o.split_at_mut(k);
        let (p, q) = (&a[k - 1], &mut b[0]);
        for y in 0..h {
            let (u, d) = (if y > 0 { p[y - 1] } else { 0 }, if y + 1 < h { p[y + 1] } else { 0 });
            let w = |v: u64| v | v << 1 | v >> 1;
            // 마름모와 정사각형을 번갈아 써서 둥글게 넓힌다.
            q[y] = w(p[y]) | if k % 2 == 0 { w(u) | w(d) } else { u | d };
        }
    }
    o
}
fn distance(c: &[f32], w: usize, h: usize) -> Vec<f32> {
    let full: Vec<u64> = (0..h).map(|y| (0..w).filter(|x| c[y * w + x] > 0.25).fold(0, |a, x| a | 1 << x)).collect();
    let r = rings(&full);
    (0..w * h).map(|i| WEIGHT[(0..STEPS).find(|k| r[*k][i / w] >> (i % w) & 1 == 1).unwrap_or(STEPS)]).collect()
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut s = [0f32; 8];
    let (ca, cb) = (a.chunks_exact(8), b.chunks_exact(8));
    let t: f32 = ca.remainder().iter().zip(cb.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in ca.zip(cb) { for i in 0..8 { s[i] += x[i] * y[i]; } }
    s.iter().sum::<f32>() + t
}

/// 대칭 양의 정부호 행렬의 연립방정식을 푼다.
fn factor(a: &mut [f64], n: usize) {
    for i in 0..n { for j in 0..=i {
        let mut s = a[i * n + j];
        for k in 0..j { s -= a[i * n + k] * a[j * n + k]; }
        a[i * n + j] = if i == j { s.max(1e-12).sqrt() } else { s / a[j * n + j] };
    } }
}
fn forward(l: &[f64], x: &mut [f64], n: usize) { for i in 0..n { for k in 0..i { x[i] -= l[i * n + k] * x[k]; } x[i] /= l[i * n + i]; } }
fn backward(l: &[f64], x: &mut [f64], n: usize) { for i in (0..n).rev() { for k in i + 1..n { x[i] -= l[k * n + i] * x[k]; } x[i] /= l[i * n + i]; } }
fn chol(a: &mut [f64], b: &[f64], n: usize) -> Vec<f64> {
    factor(a, n);
    let mut x = b.to_vec();
    forward(a, &mut x, n);
    backward(a, &mut x, n);
    x
}

/// 서로 다른 출발 자세 몇 개에서 맞춰 보고 좋은 결과들을 돌려준다.
fn guesses(c: &Ctx, starts_: usize, lib: &[Seed], tabs: &[Tab], vs: &[View], refs: &[&View], f: usize, now: &Pose) -> Vec<(Pose, f32)> {
    let mut tmp = Bits::new();
    let on: Vec<usize> = (0..vs.len()).filter(|k| vs[*k].on(f)).collect();
    if on.is_empty() { return vec![(*now, 0.)]; }
    let score = |l: usize| on.iter().map(|k| tabs[*k].0[vs[*k].at(f).unwrap()][l]).sum::<f32>();
    let mut order: Vec<(f32, usize)> = (0..lib.len()).map(|l| (score(l), l)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut starts = vec![*now];
    let at = Vec3::new(now[HIPS].x, 0., now[HIPS].z);
    let mut used: Vec<usize> = vec![];
    for (_, l) in order {
        if used.len() == starts_ { break; }
        if used.iter().any(|u| gap(&lib[*u].pose, &lib[l].pose, &c.knobs) < 5.) { continue; }
        used.push(l);
        let mut p = lib[l].pose;
        p[HIPS] += at;
        for k in 0..4 { p[FOOT + k] += at; }
        starts.push(p);
    }
    let mut r = vec![];
    let mut rate = |p: Pose| { c.residual(&p, refs, f, &mut r, &mut Bits::new()); (p, dot(&r, &r)) };
    let mut found: Vec<(Pose, f32)> = starts.into_iter().map(&mut rate).collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    found.truncate(starts_.max(4) * 2 / 3 + 1);
    let mut found: Vec<(Pose, f32)> = found.into_iter().map(|(p, _)| rate(c.search(p, None, refs, f, &mut tmp))).collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    found.truncate(3);
    // 충분히 잘 맞는 결과가 나오면 나머지 출발점은 계산하지 않는다.
    let good = 1.7 * on.len() as f32;
    let mut out: Vec<(Pose, f32)> = vec![];
    for (p, _) in found {
        let q = c.solve(p, None, &p, 0.02, refs, f, ITERS);
        out.push(q);
        if q.1 < good { return vec![q]; }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    let w = c.search(out[0].0, None, refs, f, &mut tmp);
    if w.0 != out[0].0.0 { let w = c.solve(w, None, &w, 0.02, refs, f, ITERS); if w.1 < out[0].1 { out.insert(0, w); } }
    out
}
const ITERS: usize = 4;
const STARTS: usize = 5;

/// 동작 모음의 자세 하나. 몸 중심은 원점에 둔다.
#[derive(Clone)]
pub struct Seed { pub pose: Pose, pub clip: usize }

/// 같은 회전을 나타내는 각도 가운데 앞 자세와 가장 가까운 값을 고른다.
fn unwrap(p: &mut Pose, near: &Pose) {
    use std::f32::consts::{PI, TAU};
    for s in [HIPS_R, HEAD_R, FOOT_R, FOOT_R + 1, FOOT_R + 2, FOOT_R + 3] {
        let (v, n) = (p[s], near[s]);
        let w = |v: Vec3| v - ((v - n) / TAU).round() * TAU;
        let (a, b) = (w(v), w(Vec3::new(PI - v.x, v.y + PI, v.z + PI)));
        p[s] = if a.distance_squared(n) <= b.distance_squared(n) { a } else { b };
    }
}

/// 비슷한 자세를 찾을 때 쓸 자세 모음. skip에 적은 동작은 넣지 않는다.
pub fn library(rig: &Rig, fps: f32, skip: &str, extra: &[Vec<Posed>], turns: bool) -> Vec<Seed> {
    let mut o = vec![];
    let mut add = |p: &Posed, src: Option<&Pose>, clip: usize| {
        let mut q = rig.extract(p);
        if let Some(s) = src { q[MISC].z = s[MISC].z; q[HOLD] = Vec3::new(s[HOLD].x, 0., s[HOLD].z); }
        o.push(Seed { pose: center(q), clip });
    };
    for (i, m) in crate::motion::ALL.iter().enumerate() {
        if *m == skip { continue; }
        let Some(mo) = crate::motion::make(m, rig.quad, rig.weapon, fps, 1., 1., rig.max_stride()) else { continue };
        for f in mo.frames.iter().step_by((fps / 10.).round().max(1.) as usize) { add(&rig.apply(f), Some(f), i); }
    }
    // 기본 동작에 없는, 몸이 크게 기울거나 바닥에 누운 자세도 넣어 둔다. 넘어지는 영상의 출발점이 된다.
    let hips = rig.b(Role::Hips, 2);
    for (i, m) in ["idle", "hit", "jump_loop"].iter().enumerate() {
        let Some(mo) = crate::motion::make(m, rig.quad, Weapon::None, fps, 1., 1., rig.max_stride()) else { continue };
        let up = rig.apply(&mo.frames[mo.frames.len() / 2]);
        for (dir, axis) in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z].into_iter().enumerate() {
            if rig.quad && dir < 2 { continue; }
            for deg in [35f32, 65., 90.] {
                let mut p = up.clone();
                let at = p.p(hips);
                rig.set(&mut p, hips, None, Quat::from_axis_angle(axis, deg.to_radians()) * up.r[hips]);
                // 가장 낮은 관절이 바닥 근처에 오도록 내린다.
                let low = rig.below[hips].iter().map(|j| p.p(*j).y).fold(f32::MAX, f32::min);
                let r = p.r[hips];
                rig.set(&mut p, hips, Some(at - Vec3::Y * (low - 0.06 * rig.h)), r);
                add(&p, None, 1050 + i * 4 + dir);
            }
        }
    }
    for (i, e) in extra.iter().enumerate() { for p in e.iter().step_by((e.len() / 120).max((fps / 10.) as usize).max(1)) { add(p, None, 100 + i); } }
    // 돌아선 자세. 한 대로 찍으면 앞뒤를 구분할 수 없으므로 여러 대일 때만 쓴다.
    if turns {
        let some: Vec<(Pose, usize)> = o.iter().filter(|s| s.clip < 1000).step_by(3).map(|s: &Seed| (s.pose, s.clip)).collect();
        for h in 1..8 {
            let q = Quat::from_rotation_y(h as f32 * std::f32::consts::FRAC_PI_4);
            for (a, clip) in &some {
                let mut p = rig.apply(a);
                let (at, r) = (p.p(hips), p.r[hips]);
                rig.set(&mut p, hips, Some(q * at), q * r);
                o.push(Seed { pose: center(rig.extract(&p)), clip: clip + 1000 * h });
            }
        }
    }
    o
}

fn center(mut p: Pose) -> Pose {
    let r = Vec3::new(p[ROOT].x + p[HIPS].x, 0., p[ROOT].z + p[HIPS].z);
    p[HIPS].x = 0.;
    p[HIPS].z = 0.;
    p[HIPS].y += p[ROOT].y;
    p[ROOT] = Vec3::ZERO;
    for k in 0..4 { p[FOOT + k] -= r; }
    p
}

pub struct Out { pub poses: Vec<Pose>, pub report: Value, pub warnings: Vec<String>, pub views: Vec<View>, left: f32, sign: f32 }

/// 각 카메라 프레임과 각 자세의 어긋난 정도(1-IoU). 가로 위치는 맞춘 뒤 비교한다.
fn table(c: &Ctx, lib: &[Seed], v: &View, cam: &Cam) -> (Vec<Vec<f32>>, Vec<f32>) {
    let top = (cam.cy - ROWS as f32 + 26.).round();
    let rend: Vec<(Bits, f32)> = c.par(lib.len(), |i| {
        let vs = c.px.verts(&c.rig.apply(&lib[i].pose));
        let q: Vec<Vec3> = vs.iter().map(|p| cam.project(*p)).collect();
        let (lo, hi) = q.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.x), a.1.max(p.x)));
        let mid = (lo + hi) / 2.;
        let mut b = Bits::new();
        draw(c.px, &vs, cam, [mid - COLS as f32 / 2., top], &mut b);
        (b, mid - cam.cx)
    });
    let t = c.par(v.bits.len(), |f| {
        // 세로는 바닥 위치를 유지한 채 비교한다. 창의 세로 원점 차이를 줄 단위로 옮긴다.
        let dy = (v.org[f][1] - top) as i32;
        rend.iter().map(|(b, _)| {
            let (mut i, mut u) = (0, 0);
            for y in 0..ROWS as i32 { let a = v.bits[f].0[y as usize]; let z = y + dy; let r = if (0..ROWS as i32).contains(&z) { b.0[z as usize] } else { [0; WORDS] }; for w in 0..WORDS { i += (a[w] & r[w]).count_ones(); u += (a[w] | r[w]).count_ones(); } }
            1. - if u == 0 { 0. } else { i as f32 / u as f32 }
        }).collect::<Vec<f32>>()
    });
    (t, rend.iter().map(|r| r.1).collect())
}

fn gap(a: &Pose, b: &Pose, k: &[Knob]) -> f32 { let mut b = *b; unwrap(&mut b, a); let b = &b; k.iter().filter(|x| !(POLE..POLE + 2).contains(&x.0)).map(|(s, c, d, ..)| ((a[*s][*c] - b[*s][*c]) / d).powi(2)).sum::<f32>().sqrt() }

/// 카메라 방향이 달라도 비슷하게 보이는 신호: 머리와 발의 높이, 높이별 움직임의 양
struct Sig { top: Vec<f32>, low: Vec<f32>, move_: Vec<[f32; 24]> }
fn signal(v: &View) -> Sig {
    let n = v.bits.len();
    let mut b: Vec<f32> = v.bbox.iter().map(|b| b[3]).collect();
    b.sort_by(f32::total_cmp);
    let floor = b[n * 8 / 10];
    let move_ = (0..n).map(|f| {
        let mut o = [0f32; 24];
        if f == 0 || v.weight[f] == 0. || v.weight[f - 1] == 0. { return o; }
        // 창이 움직인 만큼을 되돌려 화면에서 실제로 바뀐 점을 센다. 온몸의 가로 이동은 뺀다.
        let dy = (v.org[f][1] - v.org[f - 1][1]) as i32;
        for y in 0..ROWS as i32 {
            let q = y + dy;
            if !(0..ROWS as i32).contains(&q) { continue; }
            let (a, b) = (&v.bits[f].0[y as usize], &v.bits[f - 1].0[q as usize]);
            let c: u32 = (0..WORDS).map(|w| (a[w] ^ b[w]).count_ones()).sum();
            let h = (floor - (y as f32 + v.org[f][1])) / 6.;
            if (0. ..23.).contains(&h) { let k = h as usize; let u = h - k as f32; o[k] += c as f32 * (1. - u); o[k + 1] += c as f32 * u; }
        }
        o.map(|x| x.sqrt())
    }).collect();
    Sig { top: v.bbox.iter().map(|b| floor - b[1]).collect(), low: v.bbox.iter().map(|b| floor - b[3]).collect(), move_ }
}
/// 시간 차마다 두 신호가 얼마나 다른지. 작을수록 비슷하다.
fn quick(a: &Sig, b: &Sig, max: i32) -> Vec<(f32, i32)> {
    let (n, m) = (a.top.len(), b.top.len());
    (-max..=max).filter_map(|s| {
        let fs: Vec<(usize, usize)> = (0..n).filter_map(|f| { let g = f as i32 + s; (g >= 0 && (g as usize) < m).then_some((f, g as usize)) }).collect();
        if fs.len() * 5 < n.min(m) * 2 || fs.len() < 4 { return None; }
        let k = fs.len() as f32;
        let diff = |x: &[f32], y: &[f32]| { let d: Vec<f32> = fs.iter().map(|(f, g)| x[*f] - y[*g]).collect(); let u = d.iter().sum::<f32>() / k; d.iter().map(|v| (v - u).abs().min(12.)).sum::<f32>() / k };
        let (mut ab, mut aa, mut bb) = (0., 1e-3, 1e-3);
        let mean = |x: &[[f32; 24]], i: usize, p: bool| fs.iter().map(|q| x[if p { q.0 } else { q.1 }][i]).sum::<f32>() / k;
        for i in 0..24 { let (u, v) = (mean(&a.move_, i, true), mean(&b.move_, i, false)); for (f, g) in &fs { let (x, y) = (a.move_[*f][i] - u, b.move_[*g][i] - v); ab += x * y; aa += x * x; bb += y * y; } }
        Some((diff(&a.top, &b.top) * 0.4 + diff(&a.low, &b.low) * 0.2 + 2. * (1. - ab / (aa * bb).sqrt()), s))
    }).collect()
}

type Tab = (Vec<Vec<f32>>, Vec<f32>);

/// 화면 속 가로 위치에서 바닥 위의 위치를 구해 자세를 옮긴다.
fn place(rig: &Rig, vs: &[View], xs: &[Option<f32>], pose: &Pose) -> Pose {
    let (mut a, mut b, mut d, mut p, mut q) = (1e-3f32, 0f32, 1e-3f32, 0f32, 0f32);
    for (v, x) in vs.iter().zip(xs) { if let Some(x) = x { let (s, c) = v.cam.yaw.sin_cos(); let u = (x - v.cam.cx) / v.cam.f / rig.h; a += c * c; b -= c * s; d += s * s; p += c * u; q -= s * u; } }
    let det = a * d - b * b;
    let m = Vec3::new((p * d - b * q) / det, 0., (a * q - b * p) / det);
    let mut o = *pose;
    o[HIPS] += m;
    for k in 0..4 { o[FOOT + k] += m; }
    o
}
fn where_x(v: &View, t: &Tab, f: usize, l: usize) -> Option<f32> { v.on(f).then(|| { let g = v.at(f).unwrap(); (v.bbox[g][0] + v.bbox[g][2]) / 2. - t.1[l] }) }

/// 카메라 묶음과 시간 차가 맞는지 몇 프레임만 골라 끝까지 맞춰 본다. 카메라 한 대당 남는 오차를 돌려준다.
fn trial(c: &Ctx, lib: &[Seed], vs: &[View], tabs: &[Tab], use_: &[usize], sh: &[i32], hard: bool) -> (f32, Vec<Cam>, Vec<Pose>) {
    let mut vs: Vec<View> = vs.iter().enumerate().map(|(k, v)| { let mut w = v.clone(); w.used = use_.contains(&k); w.shift = sh[k]; w }).collect();
    let ok: Vec<usize> = (0..vs[use_[0]].bits.len() as i32 + 60).map(|f| f - 30).filter(|f| *f >= 0).map(|f| f as usize).filter(|f| use_.iter().all(|k| vs[*k].on(*f))).collect();
    if ok.len() < 4 { return (f32::MAX, vs.iter().map(|v| v.cam).collect(), vec![]); }
    let k = 8.min(ok.len());
    let fs: Vec<usize> = (0..k).map(|i| ok[(2 * i + 1) * ok.len() / (2 * k)]).collect();
    let best = |f: usize| { let g: Vec<(usize, usize)> = use_.iter().map(|k| (*k, vs[*k].at(f).unwrap())).collect(); let e = |l: usize| g.iter().map(|(k, g)| tabs[*k].0[*g][l]).sum::<f32>(); (0..lib.len()).min_by(|a, b| e(*a).total_cmp(&e(*b))).unwrap() };
    let ls: Vec<usize> = fs.iter().map(|f| best(*f)).collect();
    for k in use_ { vs[*k].cam.cx = where_x(&vs[*k], &tabs[*k], fs[0], ls[0]).unwrap(); }
    let mut ps: Vec<Pose> = fs.iter().zip(&ls).map(|(f, l)| { let x: Vec<Option<f32>> = vs.iter().zip(tabs).map(|(v, t)| where_x(v, t, *f, *l)).collect(); place(c.rig, &vs, &x, &lib[*l].pose) }).collect();
    // bundle은 프레임 번호로 자세를 찾으므로 고른 프레임만 담은 카메라를 만든다.
    let mut own: Vec<View> = vs.iter().map(|v| { let mut w = v.pick(&if v.used { fs.iter().map(|f| v.at(*f).unwrap()).collect() } else { vec![0; k] }); w.used = v.used; w }).collect();
    let sub: Vec<Tab> = vs.iter().zip(tabs).map(|(v, t)| (if v.used { fs.iter().map(|f| t.0[v.at(*f).unwrap()].clone()).collect() } else { vec![vec![]; k] }, vec![])).collect();
    let homes: Vec<Cam> = own.iter().map(|v| v.cam).collect();
    let ids: Vec<usize> = (0..k).collect();
    let mut cost = vec![f32::MAX; k];
    let limit = 2. * use_.len() as f32;
    for i in 0..if hard { 3 } else { 2 } {
        let refs: Vec<&View> = own.iter().collect();
        let r = c.par(k, |f| if cost[f] < limit { (ps[f], cost[f]) } else { guesses(c, if hard { 5 + 3 * i } else { STARTS }, lib, &sub, &own, &refs, f, &ps[f]).into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap() });
        for (f, (p, e)) in r.into_iter().enumerate() { ps[f] = p; cost[f] = e; }
        c.bundle(&mut ps, &ids, &mut own, &homes, &vec![false; homes.len()], 1e7, 4);
        let refs: Vec<&View> = own.iter().collect();
        cost = c.par(k, |f| { let (q, e) = c.solve(ps[f], None, &ps[f], 0.02, &refs, f, 4); (q, e) }).into_iter().enumerate().map(|(f, (p, e))| { ps[f] = p; e }).collect();
    }
    let good = ps.iter().zip(&cost).filter(|(_, e)| **e < 5. * use_.len() as f32).map(|(p, _)| center(*p)).collect();
    cost.sort_by(f32::total_cmp);
    let m = (k * 3 / 4).max(1);
    (cost[..m].iter().sum::<f32>() / m as f32 / use_.len() as f32, own.iter().map(|v| v.cam).collect(), good)
}

/// 모든 카메라의 시간 차를 한꺼번에 정한다. 세 대 이상이면 서로의 차이가 맞물려야 하므로 더 정확하다.
fn delays(c: &Ctx, lib: &[Seed], vs: &[View], tabs: &[Tab], use_: &[usize], fixed: &[Option<i32>], max: i32, sure: bool) -> (Vec<i32>, f32) {
    let mut out: Vec<i32> = fixed.iter().map(|f| f.unwrap_or(0)).collect();
    if use_[1..].iter().all(|k| fixed[*k].is_some()) { return (out, 0.); }
    let sg: Vec<Sig> = use_.iter().map(|k| signal(&vs[*k])).collect();
    let m = use_.len();
    let mut curve = vec![vec![]; m * m];
    for a in 0..m { for b in a + 1..m {
        let q = quick(&sg[a], &sg[b], 2 * max);
        let worst = q.iter().map(|x| x.0).fold(0., f32::max) + 0.5;
        let mut t = vec![worst; 4 * max as usize + 1];
        for (e, s) in q { t[(s + 2 * max) as usize] = e; }
        curve[a * m + b] = t;
    } }
    let cost = |a: usize, b: usize, d: i32| curve[a * m + b].get((d + 2 * max) as usize).copied().unwrap_or(9.);
    let range = |i: usize| match fixed[use_[i]] { Some(s) => s..=s, None => -max..=max };
    // 앞의 두 대는 모든 조합을, 그 뒤는 앞의 결과에 가장 잘 맞는 값을 고른다.
    let mut all: Vec<(f32, Vec<i32>)> = vec![];
    let first = fixed[use_[0]].unwrap_or(0);
    for s1 in range(1) { for s2 in if m > 2 { range(2) } else { 0..=0 } {
        let mut s = vec![first, s1];
        if m > 2 { s.push(s2); }
        for k in 3..m { let b = range(k).min_by(|x, y| { let e = |d: i32| (0..k).map(|j| cost(j, k, d - s[j])).sum::<f32>(); e(*x).total_cmp(&e(*y)) }).unwrap(); s.push(b); }
        let e = (0..m).flat_map(|a| (a + 1..m).map(move |b| (a, b))).map(|(a, b)| cost(a, b, s[b] - s[a])).sum::<f32>() / (m * (m - 1) / 2) as f32;
        all.push((e + 0.006 * s.iter().map(|x| x.abs()).sum::<i32>() as f32 / (m - 1) as f32, s));
    } }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut top: Vec<(f32, Vec<i32>)> = vec![];
    for q in all { if top.len() < 5 && top.iter().all(|t| t.1.iter().zip(&q.1).any(|(a, b)| (a - b).abs() > 2)) { top.push(q); } }
    let lim = top[0].0 + 0.35;
    top.retain(|t| t.0 < lim);
    let mut best = top[0].1.clone();
    let mut sign = top[0].0;
    if top.len() > 1 && !sure {
        // 걷기처럼 반복되는 동작은 신호만으로 구분되지 않아, 후보마다 자세를 맞춰 본다.
        let e: Vec<f32> = top.iter().map(|t| { let mut sh = out.clone(); for (i, k) in use_.iter().enumerate() { sh[*k] = t.1[i]; } trial(c, lib, vs, tabs, use_, &sh, false).0 * (0.6 + 0.2 * t.0) }).collect();
        let i = (0..e.len()).min_by(|a, b| e[*a].total_cmp(&e[*b])).unwrap();
        best = top[i].1.clone();
        sign = top[i].0;
    }
    for (i, k) in use_.iter().enumerate() { out[*k] = best[i]; }
    (out, sign)
}

#[allow(clippy::too_many_arguments)]
pub fn fit(rig: &Rig, px: &Proxy, fine: &Proxy, lib: Vec<Seed>, inputs: &[Input], max_shift: i32, fps: f32, looped: bool) -> Res<Out> {
    let front: Vec<Seed> = lib.iter().filter(|s| s.clip < 1000).cloned().collect();
    let good = |o: &Out| o.report["match_percent_before_foot_lock"].as_f64().unwrap_or(0.) > 88.;
    let mut all = once(rig, px, fine, &front, inputs, &[], max_shift, fps, looped)?;
    // 잘 맞지 않으면 눕거나 돌아선 자세까지 넣어 다시 찾는다. 처음부터 넣으면 평범한 동작의 정확도가 떨어진다.
    let mut lib = lib;
    if !good(&all) && lib.len() > front.len() {
        let o = once(rig, px, fine, &lib, inputs, &[], max_shift, fps, looped)?;
        if o.left < all.left { all = o; } else { lib = front; }
    }
    let run = |out: &[usize]| once(rig, px, fine, &lib, inputs, out, max_shift, fps, looped);
    // 다 맞춘 뒤에도 서로 어긋나면 한 대씩 빼고 끝까지 다시 맞춰, 뚜렷하게 나아지는 경우에만 그 카메라를 뺀다.
    let used: Vec<usize> = (0..inputs.len()).filter(|k| all.views[*k].used).collect();
    if used.len() < 3 || good(&all) { return Ok(all); }
    let mut tried = vec![];
    for k in &used { let out: Vec<usize> = (0..inputs.len()).filter(|j| j == k || !used.contains(j)).collect(); tried.push((*k, run(&out)?)); }
    // 자세가 맞는 정도와 움직임의 박자가 맞는 정도를 함께 본다.
    let rate = |o: &Out| o.left * (1.5 * (o.sign - 1.5)).exp();
    tried.sort_by(|a, b| rate(&a.1).total_cmp(&rate(&b.1)));
    if tried[0].1.left < 0.75 * all.left && rate(&tried[0].1) < 0.65 * rate(&tried[1].1) {
        let (k, mut o) = tried.swap_remove(0);
        o.warnings.insert(0, format!("{}: 다른 카메라와 맞지 않아 제외했습니다", inputs[k].name));
        return Ok(o);
    }
    all.warnings.push("카메라끼리 잘 맞지 않지만 어느 쪽이 잘못됐는지 가려내지 못했습니다. 비교 이미지를 확인해 주세요".into());
    Ok(all)
}

#[allow(clippy::too_many_arguments)]
fn once(rig: &Rig, px: &Proxy, fine: &Proxy, lib: &[Seed], inputs: &[Input], out: &[usize], max_shift: i32, fps: f32, looped: bool) -> Res<Out> {
    let ks = knobs(rig);
    let part = ks.iter().map(|k| part_of(rig, k.0)).collect();
    let c = Ctx { rig, px, knobs: ks, part, tries: tries(rig, lib) };
    let mut warn = vec![];
    let mut vs: Vec<View> = inputs.iter().map(|i| view(i, px.height, BODY)).collect();
    for k in out { vs[*k].used = false; }
    drop_unused(&mut warn, &vs);

    let floor = rig.floor();
    let bodies: Vec<Vec<Vec3>> = lib.iter().step_by(lib.len().div_ceil(24)).map(|l| px.verts(&rig.apply(&l.pose))).collect();
    for v in &mut vs {
        v.cam.piv = 0.;
        // 원근 때문에 가까운 부분이 커 보이는 것까지 넣어 화면 속 키와 맞춘다.
        let one = Cam { f: 1., cx: 0., cy: 0., ..v.cam };
        let mut hs: Vec<f32> = bodies.iter().map(|b| { let l = one.lens(); let (lo, hi) = b.iter().map(|p| l(*p).y).fold((f32::MAX, f32::MIN), |a, y| (a.0.min(y), a.1.max(y))); hi - lo }).collect();
        hs.sort_by(f32::total_cmp);
        v.cam.f *= px.height / hs[hs.len() * 8 / 10].max(1e-6);
        let mut b: Vec<f32> = v.bbox.iter().map(|b| b[3]).collect();
        b.sort_by(f32::total_cmp);
        v.cam.cy = b[b.len() * 7 / 10] + floor.min(0.) * v.cam.f - 1.;
    }
    // 방향을 모르거나 캐릭터가 똑바로 선 적이 없는 영상을 위해 몇 가지 크기와 방향을 시험한다.
    let probe = |v: &View, cam: &Cam| -> f32 { let (t, _) = table(&c, &lib, v, cam); let mut m: Vec<f32> = t.iter().map(|r| r.iter().copied().fold(1., f32::min)).collect(); m.sort_by(f32::total_cmp); m[..m.len() * 8 / 10 + 1].iter().sum::<f32>() / (m.len() * 8 / 10 + 1) as f32 };
    for (v, i) in vs.iter_mut().zip(inputs) {
        let mut best = (f32::MAX, v.cam);
        if i.yaw.is_none() {
            for k in 0..8 { let q = Cam { yaw: k as f32 * std::f32::consts::FRAC_PI_4, ..v.cam }; let e = probe(v, &q); if e < best.0 { best = (e, q); } }
            v.cam = best.1;
            warn.push(format!("{}: yaw가 없어 {:.0}도로 추정했습니다. 앞뒤가 바뀔 수 있으니 직접 적는 편이 정확합니다", v.name, v.cam.yaw.to_degrees()));
        }
        best = (f32::MAX, v.cam);
        for s in [0.88, 0.94, 1., 1.07, 1.15] { let q = Cam { f: v.cam.f * s, ..v.cam }; let e = probe(v, &q); if e < best.0 { best = (e, q); } }
        v.cam = best.1;
    }
    let tabs: Vec<Tab> = vs.iter().map(|v| table(&c, &lib, v, &v.cam)).collect();

    let first: Vec<Cam> = vs.iter().map(|v| v.cam).collect();
    // 1. 카메라 사이의 박자: 같은 순간이면 하나의 자세가 모든 화면에 맞아야 한다.
    let fixed: Vec<Option<i32>> = inputs.iter().enumerate().map(|(k, i)| i.shift.or((k == 0).then_some(0))).collect();
    let mut use_: Vec<usize> = (0..vs.len()).filter(|k| vs[*k].used).collect();
    let (mut sh, sign) = delays(&c, lib, &vs, &tabs, &use_, &fixed, max_shift, false);
    // 세 대 이상이면 하나씩 빼고 맞춰 본다. 남은 오차가 뚜렷하게 줄면 그 카메라가 잘못된 것이다.
    let mut tried = trial(&c, lib, &vs, &tabs, &use_, &sh, false);
    if tried.0 > 4. { let t = trial(&c, lib, &vs, &tabs, &use_, &sh, true); if t.0 < tried.0 { tried = t; } }
    while use_.len() > 2 {
        let all = tried.0;
        if all < 6. { break; }
        // 두 대씩 따로 잰 시간 차가 서로 맞물리면 모두 같은 장면을 찍은 것이다.
        let pair = |a: usize, b: usize| { let mut fx = vec![None; vs.len()]; fx[a] = Some(0); fx[b] = fixed[b].filter(|_| b > 0 && fixed[a].is_some()); delays(&c, lib, &vs, &tabs, &[a, b], &fx, max_shift, true).0[b] };
        let (a, b) = (use_[0], use_[1]);
        let ab = pair(a, b);
        if all < 15. && use_[2..].iter().all(|k| (ab + pair(b, *k) - pair(a, *k)).abs() <= 1) { break; }
        let mut best = (f32::MAX, 0, vec![], None);
        let mut seen = vec![];
        for k in &use_ {
            let u: Vec<usize> = use_.iter().copied().filter(|j| j != k).collect();
            let mut fx = fixed.clone();
            if u.iter().all(|j| fx[*j].is_none()) { fx[u[0]] = Some(0); }
            let (s, sign) = delays(&c, lib, &vs, &tabs, &u, &fx, max_shift, false);
            let e = trial(&c, lib, &vs, &tabs, &u, &s, false);
            // 자세가 맞는 정도와 움직임 신호가 맞는 정도를 함께 본다.
            let q = e.0 * (1.5 * (sign - 1.5)).exp();
            seen.push(q);
            if q < best.0 { best = (q, *k, s, Some(e)); }
        }
        seen.sort_by(f32::total_cmp);
        let left = best.3.as_ref().map_or(f32::MAX, |e| e.0);
        if left > 0.45 * all || best.0 > 0.65 * seen[1] || left > 6. { break; }
        warn.push(format!("{}: 다른 카메라와 맞지 않아 제외했습니다(뺀 뒤 남은 오차가 {:.0}% 줄었습니다)", vs[best.1].name, (1. - left / all) * 100.));
        vs[best.1].used = false;
        use_.retain(|k| *k != best.1);
        sh = best.2;
        tried = best.3.unwrap();
    }
    // 시험에서 다듬은 카메라와 자세를 이어받는다.
    let mut own = lib.to_vec();
    if tried.0 < 20. { for (v, q) in vs.iter_mut().zip(&tried.1) { v.cam = *q; } for p in &tried.2 { own.push(Seed { pose: *p, clip: usize::MAX }); } }
    let known = !tried.2.is_empty();
    let lib = &own[..];
    let tabs: Vec<Tab> = vs.iter().map(|v| table(&c, lib, v, &v.cam)).collect();
    let base = use_[0];
    for (v, s) in vs.iter_mut().zip(&sh) { v.shift = s - sh[base]; }
    let n = vs[base].bits.len();

    // 카메라의 크기는 같은 순간의 화면들이 하나의 자세에 가장 잘 맞는 값으로 고친다.
    let mut tabs = tabs;
    for _ in 0..if known { 0 } else { 2 } { for k in 0..vs.len() {
        if !vs[k].used { continue; }
        let rest: Vec<Vec<f32>> = (0..n).map(|f| (0..lib.len()).map(|l| (0..vs.len()).filter(|j| *j != k && vs[*j].on(f)).map(|j| tabs[j].0[vs[j].at(f).unwrap()][l]).sum()).collect()).collect();
        let mut best = (f32::MAX, vs[k].cam, None);
        for s in [0.86, 0.91, 0.96, 1., 1.04, 1.1, 1.16] {
            let cam = Cam { f: vs[k].cam.f * s, ..vs[k].cam };
            let t = table(&c, lib, &vs[k], &cam);
            let e: f32 = (0..n).filter(|f| vs[k].on(*f)).map(|f| t.0[vs[k].at(f).unwrap()].iter().zip(&rest[f]).map(|(a, b)| a + b).fold(9., f32::min)).sum();
            if e < best.0 { best = (e, cam, Some(t)); }
        }
        vs[k].cam = best.1;
        if let Some(t) = best.2 { tabs[k] = t; }
    } }
    let homes: Vec<Cam> = vs.iter().zip(&first).map(|(v, c)| Cam { yaw: c.yaw, pitch: c.pitch, inv: c.inv, ..v.cam }).collect();

    // 2. 프레임마다 가장 비슷하면서 앞 프레임과 자연스럽게 이어지는 자세를 고른다.
    let cost: Vec<Vec<f32>> = (0..n).map(|f| (0..lib.len()).map(|l| {
        let (mut s, mut m) = (0., 0);
        for (v, t) in vs.iter().zip(&tabs) { if v.on(f) { s += t.0[v.at(f).unwrap()][l]; m += 1; } }
        if m == 0 { 0. } else { s / m as f32 }
    }).collect()).collect();
    let step: Vec<Vec<f32>> = c.par(lib.len(), |a| lib.iter().map(|b| (gap(&lib[a].pose, &b.pose, &c.knobs) * 0.006).min(0.25) + if lib[a].clip != b.clip { 0.02 } else { 0. }).collect());
    let mut acc = cost[0].clone();
    let mut back = vec![];
    for r in &cost[1..] {
        let mut b = vec![0u16; lib.len()];
        let next = (0..lib.len()).map(|l| { let (mut m, mut at) = (f32::MAX, 0); for (p, x) in acc.iter().enumerate() { let e = x + step[p][l]; if e < m { m = e; at = p; } } b[l] = at as u16; m + r[l] }).collect();
        acc = next;
        back.push(b);
    }
    let mut at = (0..acc.len()).min_by(|a, b| acc[*a].total_cmp(&acc[*b])).unwrap();
    let mut path = vec![at];
    for b in back.iter().rev() { at = b[at] as usize; path.push(at); }
    path.reverse();
    drop((cost, step));

    // 3. 화면 속 가로 위치에서 바닥 위의 이동 경로를 구한다.
    for (v, t) in vs.iter_mut().zip(&tabs) { let x = (0..n).find_map(|f| where_x(v, t, f, path[f])); v.cam.cx = x.unwrap_or(0.); }
    let mut poses: Vec<Pose> = (0..n).map(|f| { let x: Vec<Option<f32>> = vs.iter().zip(&tabs).map(|(v, t)| where_x(v, t, f, path[f])).collect(); place(rig, &vs, &x, &lib[path[f]].pose) }).collect();
    for f in 1..n { let q = poses[f - 1]; unwrap(&mut poses[f], &q); }
    smooth(&mut poses, &c.knobs, 1);
    let before = score(&c, &poses, &vs);

    // 4. 윤곽 차이가 줄도록 자세, 카메라, 박자를 번갈아 다듬는다.
    let far: Vec<bool> = inputs.iter().map(|i| i.distance.is_some()).collect();
    let some = |n: usize, k: usize| -> Vec<usize> { let k = k.min(n); (0..k).map(|i| (2 * i + 1) * n / (2 * k)).collect() };
    {
        // 세 프레임마다 하나씩 여러 출발점에서 찾고, 그 사이는 이어서 채운다.
        let refs: Vec<&View> = vs.iter().collect();
        let mut ks: Vec<usize> = (0..n).step_by(3).collect();
        if *ks.last().unwrap() != n - 1 { ks.push(n - 1); }
        let opts: Vec<Vec<(Pose, f32)>> = c.par(ks.len(), |i| guesses(&c, STARTS, lib, &tabs, &vs, &refs, ks[i], &poses[ks[i]]));
        // 잘 맞으면서도 앞 프레임에서 자연스럽게 이어지는 순서를 고른다.
        let mut acc: Vec<f32> = opts[0].iter().map(|x| x.1).collect();
        let mut back: Vec<Vec<usize>> = vec![];
        for f in 1..ks.len() {
            let mut b = vec![];
            let next = opts[f].iter().map(|(p, e)| { let (m, at) = opts[f - 1].iter().zip(&acc).enumerate().map(|(i, ((q, _), a))| (a + 0.15 * gap(q, p, &c.knobs).min(80.), i)).fold((f32::MAX, 0), |x, y| if y.0 < x.0 { y } else { x }); b.push(at); m + e.min(80.) }).collect();
            acc = next;
            back.push(b);
        }
        let mut at = (0..acc.len()).min_by(|a, b| acc[*a].total_cmp(&acc[*b])).unwrap();
        for f in (0..ks.len()).rev() { poses[ks[f]] = opts[f][at].0; if f > 0 { at = back[f - 1][at]; } }
        for w in ks.windows(2) {
            let a = poses[w[0]];
            let mut b = poses[w[1]];
            unwrap(&mut b, &a);
            poses[w[1]] = b;
            for f in w[0] + 1..w[1] { let t = (f - w[0]) as f32 / (w[1] - w[0]) as f32; for s in 0..N { poses[f][s] = a[s].lerp(b[s], t); } }
        }
        c.bundle(&mut poses, &ks.iter().copied().step_by(ks.len().div_ceil(12)).collect::<Vec<_>>(), &mut vs, &homes, &far, 20., 5);
    }
    let mut mid = 1e9f32;
    let mut left = 0.;
    for pass in 0..PASSES {
        let refs: Vec<&View> = vs.iter().collect();
        let old = poses.clone();
        let res = c.par(n, |f| {
            let near = (f > 0 || f + 1 < n).then(|| { let mut m = old[f.max(1) - 1]; let b = old[(f + 1).min(n - 1)]; for i in 0..N { m[i] = (m[i] + b[i]) / 2.; } (m, if pass == 0 { 0.05 } else { 0.12 }) });
            if !vs.iter().any(|v| v.on(f)) { return (near.map_or(old[f], |x| x.0), 0.); }
            // 앞뒤 프레임의 자세에서도 출발해 보고 가장 잘 맞는 것을 고른다.
            let nb = near.as_ref().map(|x| x.0);
            let seen = refs.iter().filter(|v| v.on(f)).count() as f32;
            let mut best = c.solve(old[f], near, &old[f], 0.01, &refs, f, 3);
            // 이미 잘 맞은 프레임은 더 계산하지 않고, 남들보다 나쁜 프레임에 힘을 쏟는다.
            let bad = best.1 > (1.8 * mid).max(2. * seen);
            if best.1 < (1.3 * mid).max(1.2 * seen) { return best; }
            if pass < 5 {
                for g in [f.wrapping_sub(1), f + 1, f.wrapping_sub(2), f + 2] {
                    if !bad && g.abs_diff(f) > 1 { continue; }
                    if g >= n || gap(&old[g], &old[f], &c.knobs) < 3. { continue; }
                    let q = c.solve(old[g], near, &old[g], 0.01, &refs, f, 4);
                    if q.1 < best.1 { best = q; }
                }
            }
            if (1..4).contains(&pass) && bad {
                for (p, _) in guesses(&c, [0, 5, 10, 16][pass], lib, &tabs, &vs, &refs, f, &best.0) { let mut p = p; unwrap(&mut p, &old[f]); let q = c.solve(p, near, &p, 0.01, &refs, f, 4); if q.1 < best.1 { best = q; } }
            }
            if pass == 1 || (bad && pass < 5) {
                let q = c.search(best.0, nb.as_ref(), &refs, f, &mut Bits::new());
                if q.0 != best.0.0 { let q = c.solve(q, near, &q, 0.01, &refs, f, 4); if q.1 < best.1 { best = q; } }
            }
            best
        });
        let cost: Vec<f32> = res.iter().map(|x| x.1).collect();
        mid = { let mut v = cost.clone(); v.sort_by(f32::total_cmp); v[v.len() / 2] };
        poses = res.into_iter().map(|x| x.0).collect();
        left = mid / vs.iter().filter(|v| v.used).count().max(1) as f32;
        if pass + 1 == PASSES { break; }
        if pass < 4 { c.bundle(&mut poses, &some(n, 12), &mut vs, &homes, &far, [10., 4., 2., 2.][pass], 4); }
        // 박자를 앞뒤로 옮겨 봐서 더 잘 맞으면 바꾼다.
        if pass < 3 { for k in 0..vs.len() {
            if inputs[k].shift.is_some() || !vs[k].used { continue; }
            let was = vs[k].shift;
            let mut best = (f32::MIN, was);
            for s in was - 2..=was + 2 {
                if (s - vs[0].shift).abs() > max_shift && k > 0 { continue; }
                vs[k].shift = s;
                let q = score_one(&c, &poses, &vs[k]) - (s - was).abs() as f32 * 0.0003;
                if q > best.0 { best = (q, s); }
            }
            vs[k].shift = best.1;
        } }
        // 한 프레임 차이는 자세가 대신 흡수해 버리므로, 자세까지 다시 맞춘 뒤의 오차로 비교한다.
        if (2..4).contains(&pass) && vs.iter().filter(|v| v.used).count() > 1 { for k in 0..vs.len() {
            if inputs[k].shift.is_some() || !vs[k].used { continue; }
            let was = vs[k].shift;
            let fs = some(n, 16);
            let mut test = |s: i32| -> f32 {
                vs[k].shift = s;
                let refs: Vec<&View> = vs.iter().collect();
                let e = c.par(fs.len(), |i| { let f = fs[i]; if vs.iter().all(|v| !v.used || v.on(f)) { c.solve(poses[f], None, &poses[f], 0.01, &refs, f, 3).1 } else { 0. } });
                let m = e.iter().filter(|x| **x > 0.).count();
                if m < 4 { f32::MAX } else { e.iter().sum::<f32>() / m as f32 }
            };
            let now = test(was);
            let (a, b) = (test(was - 1), test(was + 1));
            vs[k].shift = if a.min(b) < 0.995 * now { if a < b { was - 1 } else { was + 1 } } else { was };
        } }
        if pass >= 1 { drop_frames(&c, &poses, &mut vs); }
    }
    if looped && n > 4 { close_loop(&mut poses); }
    let raw = score(&c, &poses, &vs);
    level(rig, px, &mut poses, &mut vs);
    // 카메라와 박자는 이어받고 화면만 더 선명하게 다시 만들어 다듬는다.
    vs = vs.iter().zip(inputs).map(|(v, i)| {
        let mut w = view(i, px.height, SHARP);
        let k = w.scale / v.scale;
        w.cam = Cam { f: v.cam.f * k, cx: v.cam.cx * k, cy: v.cam.cy * k, ..v.cam };
        (w.shift, w.used, w.weight) = (v.shift, v.used, v.weight.clone());
        w
    }).collect();
    let homes: Vec<Cam> = homes.iter().zip(&vs).map(|(h, v)| Cam { f: v.cam.f, cx: v.cam.cx, cy: v.cam.cy, ..*h }).collect();
    let feet = if rig.quad { 4 } else { 2 };
    // 앞 절반은 발까지 자유롭게, 뒤 절반은 디딘 발을 한 자리에 고정한 채 나머지 몸만 맞춘다.
    let mut held = vec![[false; 4]; n];
    let with = |h: [bool; 4]| { let ks: Vec<Knob> = c.knobs.iter().copied().filter(|k| !(FOOT..FOOT + 4).contains(&k.0) || !h[k.0 - FOOT]).collect(); let part = ks.iter().map(|k| part_of(rig, k.0)).collect(); Ctx { rig, px: fine, knobs: ks, part, tries: Default::default() } };
    for i in 0..4 {
        if i == 2 {
            lock_feet(rig, &mut poses, fps);
            for k in 0..feet { for f in 1..n { let (a, b) = (poses[f - 1][FOOT + k], poses[f][FOOT + k]); if a.y == 0. && b.y == 0. && (a - b).length() < 1e-5 { held[f][k] = true; held[f - 1][k] = true; } } }
        }
        if i == 1 || i == 3 { with([i == 3; 4]).bundle(&mut poses, &some(n, 16), &mut vs, &homes, &far, 0.5, 3); }
        let refs: Vec<&View> = vs.iter().collect();
        let old = poses.clone();
        poses = c.par(n, |f| { let mut m = old[f.max(1) - 1]; let b = old[(f + 1).min(n - 1)]; for i in 0..N { m[i] = (m[i] + b[i]) / 2.; } with(held[f]).solve(old[f], Some((m, 0.04)), &old[f], 0.004, &refs, f, 3).0 });
    }
    if looped && n > 4 { close_loop(&mut poses); }
    let after = { let q: Vec<f32> = vs.iter().zip(inputs).filter(|(v, _)| v.used).map(|(v, i)| exact(&c, fine, &poses, v, &i.masks, false)).collect(); q.iter().sum::<f32>() / q.len().max(1) as f32 };

    let mut cams = vec![];
    for (k, v) in vs.iter().enumerate() {
        let all: Vec<usize> = (0..n).filter(|f| v.at(*f).is_some()).collect();
        let q = c.par(all.len(), |i| c.iou(&poses[all[i]], v, all[i], &mut Bits::new()));
        let use_: Vec<f32> = all.iter().zip(&q).filter(|(f, _)| v.on(**f)).map(|x| *x.1).collect();
        
        let skipped = all.iter().filter(|f| v.used && !v.on(**f)).count();
        if skipped > 0 { warn.push(format!("{}: 튄 프레임 {skipped}개를 제외했습니다", v.name)); }
        cams.push(json!({"file": v.name, "used": v.used, "yaw_deg": r1(v.cam.yaw.to_degrees()), "pitch_deg": r1(v.cam.pitch.to_degrees()), "delay_frames": v.shift - vs[0].shift,
            "match_percent": r1(exact(&c, fine, &poses, v, &inputs[k].masks, false) * 100.), "match_percent_all_frames": r1(exact(&c, fine, &poses, v, &inputs[k].masks, true) * 100.), "worst_frame_percent": if v.used { json!(r1(use_.iter().copied().fold(1., f32::min) * 100.)) } else { Value::Null }, "skipped_frames": skipped, "yaw_error_from_job": inputs[k].yaw.map(|y| r1(v.cam.yaw.to_degrees() - y))}));
    }
    if after < 0.8 { warn.push(format!("윤곽 일치율이 {:.0}%로 낮습니다. sheets의 비교 이미지에서 윤곽과 방향(yaw)을 확인해 주세요", after * 100.)); }
    if vs.iter().filter(|v| v.used).count() == 1 { warn.push("카메라가 하나뿐이라 앞뒤 깊이와 좌우 다리 구분은 추정입니다".into()); }
    let report = json!({"match_percent_start": r1(before * 100.), "match_percent": r1(after * 100.), "match_percent_before_foot_lock": r1(raw * 100.), "frames": n, "cameras": cams});
    Ok(Out { poses, report, warnings: warn, views: vs, left, sign })
}
const PASSES: usize = 6;
fn r1(x: f32) -> f64 { (x as f64 * 10.).round() / 10. }

fn drop_unused(w: &mut Vec<String>, vs: &[View]) {
    let m = vs.iter().map(|v| v.bits.len()).max().unwrap_or(0);
    for v in vs { if v.bits.len() * 2 < m { w.push(format!("{}: 다른 영상보다 훨씬 짧습니다", v.name)); } }
}
fn score_one(c: &Ctx, p: &[Pose], v: &View) -> f32 {
    let f: Vec<usize> = (0..p.len()).filter(|f| v.on(*f)).collect();
    if f.is_empty() { return 0.; }
    c.par(f.len(), |i| c.iou(&p[f[i]], v, f[i], &mut Bits::new())).iter().sum::<f32>() / f.len() as f32
}
/// 줄인 화면이 아니라 원본 크기의 윤곽과 비교한 일치율(겹친 넓이 / 합친 넓이). 프레임이 많으면 고르게 골라 잰다.
fn exact(c: &Ctx, px: &Proxy, p: &[Pose], v: &View, masks: &[Mask], all: bool) -> f32 {
    let f: Vec<usize> = (0..p.len()).filter(|f| if all { v.at(*f).is_some() } else { v.on(*f) }).collect();
    let f: Vec<usize> = f.iter().copied().step_by(f.len().div_ceil(48).max(1)).collect();
    if f.is_empty() { return 0.; }
    let k = v.scale;
    let cam = Cam { f: v.cam.f / k, cx: v.cam.cx / k, cy: v.cam.cy / k, ..v.cam };
    c.par(f.len(), |i| {
        let m = &masks[v.at(f[i]).unwrap()];
        let l = cam.lens();
        let q: Vec<Vec3> = px.verts(&c.rig.apply(&p[f[i]])).iter().map(|x| l(*x)).collect();
        let mut on = vec![false; m.w * m.h];
        for t in &px.t {
            let mut t = t.map(|i| q[i as usize]);
            t.sort_by(|a, b| a.y.total_cmp(&b.y));
            let [a, b, c] = t;
            for y in (a.y - 0.5).ceil().max(0.) as usize..((c.y - 0.5).ceil().max(0.) as usize).min(m.h) {
                let yc = y as f32 + 0.5;
                let x = |p: Vec3, q: Vec3| p.x + (q.x - p.x) * (yc - p.y) / (q.y - p.y).max(1e-6);
                let (l, r) = (x(a, c), if yc < b.y { x(a, b) } else { x(b, c) });
                let (x0, x1) = ((l.min(r) - 0.5).ceil().max(0.) as usize, ((l.max(r) - 0.5).ceil().max(0.) as usize).min(m.w));
                if x0 < x1 { on[y * m.w + x0..y * m.w + x1].fill(true); }
            }
        }
        let (mut i, mut u) = (0, 0);
        for (k, a) in on.iter().enumerate() { let b = m.on(k); i += (*a && b) as usize; u += (*a || b) as usize; }
        i as f32 / u.max(1) as f32
    }).iter().sum::<f32>() / f.len() as f32
}
fn score(c: &Ctx, p: &[Pose], vs: &[View]) -> f32 { let q: Vec<f32> = vs.iter().filter(|v| v.used).map(|v| score_one(c, p, v)).collect(); q.iter().sum::<f32>() / q.len().max(1) as f32 }

/// 한 카메라만 갑자기 어긋난 프레임을 뺀다.
fn drop_frames(c: &Ctx, poses: &[Pose], vs: &mut [View]) {
    if vs.iter().filter(|v| v.used).count() < 2 { return; }
    let q: Vec<Vec<f32>> = vs.iter().map(|v| c.par(poses.len(), |f| if v.on(f) { c.iou(&poses[f], v, f, &mut Bits::new()) } else { -1. })).collect();
    let med: Vec<f32> = q.iter().map(|x| { let mut y: Vec<f32> = x.iter().copied().filter(|v| *v >= 0.).collect(); y.sort_by(f32::total_cmp); y.get(y.len() / 2).copied().unwrap_or(0.) }).collect();
    for k in 0..vs.len() {
        if !vs[k].used { continue; }
        let bad: Vec<usize> = (0..poses.len()).filter(|f| q[k][*f] >= 0. && q[k][*f] < med[k] - 0.2 && (0..vs.len()).any(|j| j != k && q[j][*f] >= 0. && q[j][*f] > med[j] - 0.05)).collect();
        if bad.len() * 4 > poses.len() { continue; }
        for f in bad { if let Some(g) = vs[k].at(f) { vs[k].weight[g] = 0.; } }
    }
}

fn smooth(p: &mut [Pose], k: &[Knob], times: usize) {
    for _ in 0..times {
        let o = p.to_vec();
        for f in 1..p.len().saturating_sub(1) { for (s, c, ..) in k { p[f][*s][*c] = (o[f - 1][*s][*c] + 2. * o[f][*s][*c] + o[f + 1][*s][*c]) / 4.; } }
    }
}
/// 마지막 몇 프레임을 첫 자세로 이어 준다. 이동한 거리는 유지한다.
fn close_loop(p: &mut [Pose]) {
    let n = p.len();
    let m = p[n - 1][HIPS] - p[0][HIPS];
    let m = Vec3::new(m.x, 0., m.z);
    let w = (n / 5).clamp(2, 10);
    let mut end = p[0];
    end[HIPS] += m;
    for k in 0..4 { end[FOOT + k] += m; }
    let d: Vec<Vec3> = (0..N).map(|i| end[i] - p[n - 1][i]).collect();
    for i in 0..w { let t = (i + 1) as f32 / w as f32; let t = t * t * (3. - 2. * t); for (k, d) in d.iter().enumerate() { p[n - w + i][k] += *d * t; } }
}
/// 몸의 가장 낮은 점이 바닥에 닿도록 몸 전체를 옮긴다. 카메라도 같이 옮겨 화면은 그대로 둔다.
fn level(rig: &Rig, px: &Proxy, p: &mut [Pose], vs: &mut [View]) {
    let low = |q: &Posed| px.verts(q).iter().map(|v| v.y).fold(f32::MAX, f32::min);
    // 공중에 뜬 프레임이 섞여 있어도 되도록 낮은 쪽 4분의 1 지점을 쓴다.
    let mut ys: Vec<f32> = p.iter().map(|q| low(&rig.apply(q))).collect();
    ys.sort_by(f32::total_cmp);
    let b = (ys[ys.len() / 4] - low(&rig.rest)) / rig.h;
    if b.abs() > 0.3 { return; }
    for q in p.iter_mut() { q[HIPS].y -= b; for k in 0..4 { q[FOOT + k].y -= b; } }
    for v in vs { v.cam.piv -= b * rig.h; }
}
/// 바닥에 붙어 거의 멈춘 발은 한 자리에 고정한다.
fn lock_feet(rig: &Rig, p: &mut [Pose], fps: f32) {
    for k in 0..if rig.quad { 4 } else { 2 } {
        let pos: Vec<Vec3> = p.iter().map(|p| p[FOOT + k]).collect();
        for (q, o) in p.iter_mut().zip(crate::edit::lock_offsets(&pos, fps)) { q[FOOT + k] += o; q[FOOT + k].y = q[FOOT + k].y.max(0.); }
    }
}

/// 이동 거리를 루트 뼈로 옮긴다. 제자리 동작은 이동을 없앤다. 루트 모션 여부를 함께 돌려준다.
pub fn finish(poses: &[Pose], in_place: bool, looped: bool) -> (Vec<Pose>, bool) {
    let n = poses.len();
    let flat = |v: Vec3| Vec3::new(v.x, 0., v.z);
    let at: Vec<Vec3> = poses.iter().map(|p| flat(p[HIPS])).collect();
    let go = at[n - 1] - at[0];
    let line = in_place || looped;
    let moved = !in_place && at.iter().any(|p| p.distance(at[0]) > 0.25);
    let out = poses.iter().enumerate().map(|(f, p)| {
        let mut o = *p;
        let path = if line { go * f as f32 / (n - 1) as f32 } else { let r = 4.min(f).min(n - 1 - f); at[f - r..=f + r].iter().sum::<Vec3>() / (2 * r + 1) as f32 - at[0] };
        o[HIPS] -= at[0];
        for k in 0..4 { o[FOOT + k] -= at[0]; }
        if in_place { o[HIPS] -= path; for k in 0..4 { o[FOOT + k] -= path; } } else if moved { o[ROOT] = path; o[HIPS] -= path; }
        o
    }).collect();
    (out, moved)
}

/// 비교 이미지: 초록=겹침, 빨강=영상에만, 파랑=3D에만
pub fn compare(rig: &Rig, px: &Proxy, o: &Out, cols: usize) -> crate::render::Img {
    let n = o.poses.len();
    let mut im = crate::render::Img::new(cols * COLS, o.views.len() * ROWS);
    let mut t = Bits::new();
    for (r, v) in o.views.iter().enumerate() { for c in 0..cols {
        let f = c * (n - 1) / (cols - 1).max(1);
        let Some(g) = v.at(f) else { continue };
        draw(px, &px.verts(&rig.apply(&o.poses[f])), &v.cam, v.org[g], &mut t);
        let w = v.on(f);
        for y in 0..ROWS { for x in 0..COLS {
            let q = match (v.bits[g].get(x, y), t.get(x, y)) { (true, true) => [70, 200, 120], (true, false) => [235, 70, 70], (false, true) => [70, 120, 235], _ => continue };
            im.px[(r * ROWS + y) * im.w + c * COLS + x] = if w { q } else { q.map(|v: u8| v / 3 + 30) };
        } }
    } }
    im
}
