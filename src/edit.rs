//! 이미 만들어진 동작을 고친다. 만든 동작과 가져온 동작 모두에 쓸 수 있다.
use crate::glb::Res;
use crate::rig::{Posed, Rig, Role, Role::*, Weapon};
use glam::{EulerRot, Mat3, Quat, Vec3};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Edit {
    pub trim: Option<[f32; 2]>,
    pub speed: Option<f32>,
    pub mirror: bool,
    pub rotate: Vec<Rotate>,
    #[serde(rename = "move")]
    pub shift: Vec<Move>,
    pub smooth: usize,
    pub lock_feet: bool,
    pub grip: Option<bool>,
    pub close_loop: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rotate { bone: String, deg: [f32; 3], #[serde(flatten)] when: When }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move { bone: String, cm: [f32; 3], #[serde(flatten)] when: When }
#[derive(Deserialize)]
pub struct When { from: Option<f32>, to: Option<f32>, #[serde(default = "blend")] blend: f32 }
fn blend() -> f32 { 0.1 }
impl When {
    /// 구간 안에서는 1, 앞뒤 blend초 동안 부드럽게 0이 된다.
    fn w(&self, t: f32) -> f32 {
        let b = self.blend.max(1e-4);
        let a = self.from.map_or(1., |f| ((t - f) / b + 1.).clamp(0., 1.));
        let z = self.to.map_or(1., |e| ((e - t) / b + 1.).clamp(0., 1.));
        let u = a.min(z);
        u * u * (3. - 2. * u)
    }
}

fn mix(a: &Posed, b: &Posed, u: f32) -> Posed {
    let mut o = a.clone();
    for (x, y) in o.l.iter_mut().zip(&b.l) { x.t = x.t.lerp(y.t, u); x.r = x.r.slerp(y.r, u); x.s = x.s.lerp(y.s, u); }
    o
}
fn limb(rig: &Rig, r: Role, s: usize) -> Option<(usize, usize, usize, Vec3)> {
    Some(match r { Hand => (rig.b(UpArm, s), rig.b(LoArm, s), rig.b(Hand, s), -Vec3::Z), Foot => (rig.b(Thigh, s), rig.b(Calf, s), rig.b(Foot, s), Vec3::Z), _ => return None })
}
/// 손이나 발을 원하는 위치로 옮긴다. 손발의 방향은 그대로 둔다.
pub fn reach(rig: &Rig, p: &mut Posed, r: Role, s: usize, to: Vec3) {
    let (u, l, e, def) = limb(rig, r, s).unwrap();
    let ax = p.p(e) - p.p(u);
    let m = p.p(l) - p.p(u);
    let o = m - ax * (m.dot(ax) / ax.length_squared().max(1e-9));
    let pole = if o.length() < 0.02 * rig.h { p.r[u] * rig.rest.r[u].inverse() * def } else { o };
    let keep = p.r[e];
    rig.ik(p, (u, l, e), to, rig.pole_of(u, l, e, def), pole);
    rig.set(p, e, None, keep);
}

/// 디딘 발을 고정할 때 프레임마다 옮겨야 할 거리. 길이는 다리 길이 단위다.
pub fn lock_offsets(pos: &[Vec3], fps: f32) -> Vec<Vec3> {
    let n = pos.len();
    let still = |f: usize| { let (i, j) = (f.saturating_sub(1), (f + 1).min(n - 1)); let d = pos[j] - pos[i]; Vec3::new(d.x, 0., d.z).length() * fps / (j - i).max(1) as f32 };
    let on: Vec<bool> = (0..n).map(|f| pos[f].y < 0.07 && still(f) < 0.45).collect();
    let mut off = vec![None; n];
    let mut f = 0;
    while f < n {
        if !on[f] { f += 1; continue; }
        let a = f;
        // 천천히 끌리는 발까지 한 자리에 묶지 않도록, 처음 자리에서 벗어나면 끊는다.
        while f < n && on[f] && Vec3::new(pos[f].x - pos[a].x, 0., pos[f].z - pos[a].z).length() < 0.06 { f += 1; }
        if f - a < 3 { continue; }
        let m = |c: usize| { let mut x: Vec<f32> = pos[a..f].iter().map(|p| p[c]).collect(); x.sort_by(f32::total_cmp); x[x.len() / 2] };
        let t = Vec3::new(m(0), 0., m(2));
        for i in a..f { off[i] = Some(t - pos[i]); }
    }
    // 고정 구간 밖에서는 네 프레임에 걸쳐 원래 위치로 돌아간다. 양쪽 구간의 영향은 가까운 쪽을 더 따른다.
    (0..n).map(|f| {
        if let Some(o) = off[f] { return o; }
        let side = |it: &mut dyn Iterator<Item = usize>| it.take(4).enumerate().find_map(|(d, g)| off[g].map(|o: Vec3| (1. - (d + 1) as f32 / 5., Vec3::new(o.x, 0., o.z))));
        let (a, b) = (side(&mut (0..f).rev()), side(&mut (f + 1..n)));
        let mut o = Vec3::ZERO;
        let s: f32 = [a, b].iter().flatten().map(|x| x.0).sum::<f32>().max(1.);
        for (w, v) in [a, b].into_iter().flatten() { o += v * (w * w * (3. - 2. * w)) / s; }
        o
    }).collect()
}

pub fn lock_feet(rig: &Rig, fr: &mut [Posed], fps: f32) {
    for s in 0..2 { for r in if rig.quad { vec![Foot, Hand] } else { vec![Foot] } {
        let e = rig.b(r, s);
        let base = rig.rest.p(e).y;
        let pos: Vec<Vec3> = fr.iter().map(|p| { let mut v = p.p(e); v.y -= base; v / rig.h }).collect();
        for (p, o) in fr.iter_mut().zip(lock_offsets(&pos, fps)) {
            // 뒤꿈치를 드는 동작은 남겨 둔다.
            let o = Vec3::new(o.x, 0., o.z) * rig.h;
            if o.length() > 1e-5 { let to = p.p(e) + o; reach(rig, p, r, s, to); }
        }
    } }
}

fn mirror(rig: &Rig, p: &Posed) -> Posed {
    let r = &rig.rest;
    let q = |i: usize| { let d = p.r[i] * r.r[i].inverse(); Quat::from_xyzw(d.x, -d.y, -d.z, d.w) };
    let mx = |v: Vec3| Vec3::new(-v.x, v.y, v.z);
    let mut o = r.clone();
    if let Some(i) = rig.root { rig.set(&mut o, i, Some(r.p(i) + mx(p.p(i) - r.p(i))), q(i) * r.r[i]); }
    let h = rig.b(Hips, 2);
    rig.set(&mut o, h, Some(r.p(h) + mx(p.p(h) - r.p(h))), q(h) * r.r[h]);
    for c in [Spine, Neck, Tail] { for &i in &rig.chain[&c] { rig.set(&mut o, i, None, q(i) * r.r[i]); } }
    for c in [Head, Jaw] { if let Some(i) = rig.get(c, 2) { rig.set(&mut o, i, None, q(i) * r.r[i]); } }
    for s in 0..2 {
        for c in [Clav, UpArm, LoArm, Hand, FToe, Thigh, Calf, Foot, Toe, Thumb] { if let (Some(i), Some(j)) = (rig.get(c, s), rig.get(c, 1 - s)) { rig.set(&mut o, i, None, q(j) * r.r[i]); } }
        for (&i, &j) in rig.fingers[s].iter().zip(&rig.fingers[1 - s]) { rig.set(&mut o, i, None, q(j) * r.r[i]); }
    }
    o
}

/// 왼손으로 오른손의 무기를 함께 잡는다.
fn grip(rig: &Rig, p: &mut Posed) {
    let Some(w) = rig.weapon_bone else { return };
    let r = &rig.rest;
    let len = r.p(rig.b(LoArm, 0)).distance(r.p(rig.b(UpArm, 0))) + r.p(rig.b(Hand, 0)).distance(r.p(rig.b(LoArm, 0)));
    let (y, z) = (p.r[w] * Vec3::Y, p.r[w] * Vec3::Z);
    let g = p.p(rig.b(Hand, 1));
    let to = if rig.weapon == Weapon::Rifle { g + z * 0.52 * len } else { g - y * 0.17 * len };
    let sh = p.p(rig.b(UpArm, 0));
    // 팔이 닿지 않는 자세에서는 억지로 당기지 않는다.
    let far = (to - sh).length() / len;
    let k = ((1.12 - far) / 0.15).clamp(0., 1.);
    if k <= 0. { return; }
    let e = rig.b(Hand, 0);
    let from = p.p(e);
    reach(rig, p, Hand, 0, from.lerp(to, k));
    if rig.weapon == Weapon::Sword {
        let fd = (p.p(e) - p.p(rig.b(LoArm, 0))).normalize();
        let f = (fd - y * fd.dot(y)).normalize_or(z);
        let (rf, rt) = rig.thumb(0);
        let q = Quat::from_mat3(&Mat3::from_cols(y.cross(f), y, f)) * Quat::from_mat3(&Mat3::from_cols(rt.cross(rf), rt, rf)).inverse() * r.r[e];
        let c = p.r[e];
        rig.set(p, e, None, c.slerp(q, k));
    }
}

fn part(b: &str) -> Res<(Role, Option<usize>)> { crate::rig::canon(b).ok_or(format!("고칠 뼈 이름을 알 수 없습니다: {b}. 예: spine, head, upperarm_r, hand_l")) }
fn turned(rig: &Rig, bone: &str) -> Res<Vec<usize>> {
    let list = match bone {
        "spine" => rig.chain[&Spine].clone(), "neck" => rig.chain[&Neck].clone(), "tail" => rig.chain[&Tail].clone(),
        b => { let (r, s) = part(b)?; rig.get(r, s.unwrap_or(2)).into_iter().collect() }
    };
    if list.is_empty() { Err(format!("모델에 없는 뼈입니다: {bone}")) } else { Ok(list) }
}
fn moved(bone: &str) -> Res<(Role, Option<usize>)> {
    match part(bone)? { p @ ((Hips, _) | (Hand | Foot, Some(_))) => Ok(p), _ => Err(format!("move는 pelvis, hand_l/r, foot_l/r에만 쓸 수 있습니다: {bone}")) }
}
impl Edit {
    /// 동작을 계산하지 않고도 알 수 있는 실수를 찾는다.
    pub fn check(&self, rig: &Rig) -> Res<()> {
        if let Some([a, b]) = self.trim { if b <= a { return Err(format!("trim 구간이 잘못되었습니다: {a}~{b}초")); } }
        if self.speed.is_some_and(|s| !(0.1..=10.).contains(&s)) { return Err("speed는 0.1~10 사이여야 합니다".into()); }
        for x in &self.rotate { turned(rig, &x.bone)?; }
        for x in &self.shift { moved(&x.bone)?; }
        Ok(())
    }
}

pub fn apply(rig: &Rig, mut fr: Vec<Posed>, e: &Edit, fps: f32, auto_grip: bool) -> Res<Vec<Posed>> {
    e.check(rig)?;
    if let Some([a, b]) = e.trim {
        let (i, j) = ((a.max(0.) * fps).round() as usize, ((b * fps).round() as usize + 1).min(fr.len()));
        if i + 2 > j { return Err(format!("trim 구간이 잘못되었습니다: {a}~{b}초")); }
        fr = fr.drain(i..j).collect();
    }
    if let Some(s) = e.speed {
        let n = (((fr.len() - 1) as f32 / s).round() as usize).max(1);
        fr = (0..=n).map(|i| { let t = i as f32 / n as f32 * (fr.len() - 1) as f32; let k = (t as usize).min(fr.len() - 2); let mut p = mix(&fr[k], &fr[k + 1], t - k as f32); rig.update(&mut p); p }).collect();
    }
    if e.mirror { fr = fr.iter().map(|p| mirror(rig, p)).collect(); }
    for x in &e.rotate {
        let list = turned(rig, &x.bone)?;
        let d = x.deg.map(f32::to_radians);
        for (f, p) in fr.iter_mut().enumerate() {
            let w = x.when.w(f as f32 / fps) / list.len() as f32;
            if w == 0. { continue; }
            // 캐릭터가 바라보는 방향을 기준으로 돌린다.
            let face = rig.root.map_or(Quat::IDENTITY, |r| p.r[r] * rig.rest.r[r].inverse());
            let q = face * Quat::from_euler(EulerRot::YXZ, d[1] * w, d[0] * w, d[2] * w) * face.inverse();
            for &i in &list { let r = q * p.r[i]; rig.set(p, i, None, r); }
        }
    }
    for x in &e.shift {
        let (r, s) = moved(&x.bone)?;
        let by = Vec3::from_array(x.cm) / 100.;
        for (f, p) in fr.iter_mut().enumerate() {
            let w = x.when.w(f as f32 / fps);
            if w == 0. { continue; }
            let face = rig.root.map_or(Quat::IDENTITY, |r| p.r[r] * rig.rest.r[r].inverse());
            let by = face * by * w;
            match (r, s) {
                (Hips, _) => {
                    // 골반만 옮기고 발은 제자리에 둔다.
                    let feet: Vec<(Role, usize, Vec3)> = (0..2).flat_map(|s| if rig.quad { vec![(Foot, s), (Hand, s)] } else { vec![(Foot, s)] }).map(|(r, s)| (r, s, p.p(rig.b(r, s)))).collect();
                    let h = rig.b(Hips, 2);
                    let (to, q) = (p.p(h) + by, p.r[h]);
                    rig.set(p, h, Some(to), q);
                    for (r, s, t) in feet { reach(rig, p, r, s, t); }
                }
                (_, Some(s)) => { let to = p.p(rig.b(r, s)) + by; reach(rig, p, r, s, to); }
                _ => {}
            }
        }
    }
    for _ in 0..e.smooth.min(20) {
        let o = fr.clone();
        for f in 1..fr.len().saturating_sub(1) {
            let m = mix(&o[f - 1], &o[f + 1], 0.5);
            fr[f] = mix(&o[f], &m, 0.5);
            rig.update(&mut fr[f]);
        }
    }
    if e.lock_feet { lock_feet(rig, &mut fr, fps); }
    if e.grip.unwrap_or(auto_grip) { for p in &mut fr { grip(rig, p); } }
    if e.close_loop && fr.len() > 4 {
        let n = fr.len();
        let w = (n / 4).clamp(2, 12);
        let mut end = fr[0].clone();
        // 이동한 거리는 남기고 자세만 처음으로 되돌린다.
        if let Some(r) = rig.root { end.l[r].t = fr[n - 1].l[r].t; }
        for i in 0..w { let t = (i + 1) as f32 / w as f32; let k = n - w + i; let mut p = mix(&fr[k], &end, t * t * (3. - 2. * t)); rig.update(&mut p); fr[k] = p; }
    }
    Ok(fr)
}
