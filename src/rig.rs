//! 뼈 이름을 역할로 짝짓고, 역할 단위의 자세를 실제 골격에 적용한다.
//! 계산 좌표계: X=캐릭터의 왼쪽, Y=위, Z=앞.
use crate::glb::{topo, Glb, Node, Prim, Res, Skin, Trs};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Role { Hips, Spine, Neck, Head, Jaw, Tail, Clav, UpArm, LoArm, Hand, FToe, Thigh, Calf, Foot, Toe, Finger, Thumb }
use Role::*;

pub const ROOT: usize = 0;
pub const HIPS: usize = 1; // 엉덩이 위치(다리 길이 단위)
pub const HIPS_R: usize = 2; // (숙임, 회전, 기울임) 라디안
pub const CHEST_R: usize = 3; // 엉덩이 기준
pub const HEAD_R: usize = 4; // 루트 기준
pub const HAND: usize = 5; // 어깨 기준(바깥, 위, 앞), 팔 길이 단위. [왼손, 오른손]
pub const POLE: usize = 7;
pub const FOOT: usize = 9; // 기본 위치에서의 이동. [왼, 오, 앞왼, 앞오]
pub const FOOT_R: usize = 13;
pub const WDIR: usize = 17; // 칼날 또는 총구 방향
pub const MISC: usize = 18; // (루트 회전, 턱, 손가락 굽힘)
pub const TAIL: usize = 19;
pub const HOLD: usize = 20; // (왼손으로 무기 잡기, 몸 말기, 무기 방향 사용)
pub const N: usize = 21;
#[derive(Clone, Copy)]
pub struct Pose(pub [Vec3; N]);
impl std::ops::Index<usize> for Pose { type Output = Vec3; fn index(&self, i: usize) -> &Vec3 { &self.0[i] } }
impl std::ops::IndexMut<usize> for Pose { fn index_mut(&mut self, i: usize) -> &mut Vec3 { &mut self.0[i] } }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Weapon { None, Sword, Rifle }

pub fn eul(v: Vec3) -> Quat { Quat::from_euler(EulerRot::YXZ, v.y, v.x, v.z) }

fn tokens(name: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let (mut cur, mut low) = (String::new(), false);
    for c in name.chars() {
        if !c.is_alphabetic() || (c.is_uppercase() && low) {
            if !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
        }
        if c.is_alphabetic() { cur.extend(c.to_lowercase()); }
        low = c.is_lowercase();
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

/// (역할, 좌우). 좌=0, 우=1, 가운데=None
fn classify(name: &str) -> Option<(Role, Option<usize>)> {
    let tk = tokens(name);
    let mut side = None;
    let (mut front, mut rest) = (false, vec![]);
    for t in &tk {
        match t.as_str() {
            "l" | "left" => side = Some(0),
            "r" | "right" => side = Some(1),
            "ik" | "end" | "nub" | "twist" | "roll" | "eye" | "ear" | "pole" | "target" | "ctrl" | "helper" => return None,
            "front" | "f" => front = true,
            "hind" | "rear" | "mixamorig" | "bip" | "b" | "j" | "c" | "def" | "bn" | "bone" | "jnt" | "joint" => {}
            x => rest.push(x.to_string()),
        }
    }
    let mut s = rest.concat();
    if side.is_none() {
        for (p, k) in [("left", 0), ("right", 1)] { if let Some(x) = s.strip_prefix(p) { s = x.to_string(); side = Some(k); break; } }
    }
    let has = |w: &[&str]| w.iter().any(|x| s.contains(x));
    if has(&["twist", "weapon", "hair", "skirt", "cloth", "breast", "corrective", "metacarpal", "eyelid", "prop"]) { return None; }
    if side.is_some() {
        if s.contains("foreleg") { front = true; }
        if has(&["thumb"]) { return Some((Thumb, side)); }
        if has(&["index", "middle", "ring", "pinky", "little", "finger"]) { return Some((Finger, side)); }
        let r = if has(&["toe", "ball"]) { if front { FToe } else { Toe } }
            else if has(&["clavicle", "collar", "shoulder", "scapula"]) { Clav }
            else if has(&["forearm", "lowerarm", "lowarm", "elbow"]) { LoArm }
            else if has(&["arm"]) { UpArm }
            else if has(&["hand", "wrist"]) { Hand }
            else if has(&["foot", "ankle", "paw"]) { if front { Hand } else { Foot } }
            else if has(&["thigh", "upleg", "upperleg", "hip"]) { if front { UpArm } else { Thigh } }
            else if has(&["calf", "shin", "leg", "knee"]) { if front { LoArm } else { Calf } }
            else { return None };
        return Some((r, side));
    }
    Some((if has(&["pelvis", "hip"]) { Hips } else if has(&["spine", "chest", "torso", "abdomen"]) { Spine }
        else if has(&["neck"]) { Neck } else if has(&["head"]) { Head } else if has(&["jaw"]) { Jaw }
        else if has(&["tail"]) { Tail } else { return None }, None))
}

pub fn canon(s: &str) -> Option<(Role, Option<usize>)> {
    let (b, side) = match s { _ if s.ends_with("_l") => (&s[..s.len() - 2], Some(0)), _ if s.ends_with("_r") => (&s[..s.len() - 2], Some(1)), _ => (s, None) };
    let r = match (b, side.is_some()) {
        ("pelvis", false) => Hips, ("head", false) => Head, ("jaw", false) => Jaw,
        ("clavicle", true) => Clav, ("upperarm", true) => UpArm, ("lowerarm", true) => LoArm, ("hand", true) => Hand, ("front_toe", true) => FToe,
        ("thigh", true) => Thigh, ("calf", true) => Calf, ("foot", true) => Foot, ("ball", true) => Toe,
        (x, false) if x.starts_with("spine_") => Spine, (x, false) if x.starts_with("neck_") => Neck, (x, false) if x.starts_with("tail_") => Tail,
        _ => return None,
    };
    Some((r, side))
}

pub struct Rig {
    pub nodes: Vec<Node>,
    pub order: Vec<usize>,
    pub below: Vec<Vec<usize>>, // 자신과 모든 자손(부모가 먼저)
    pub joints: Vec<usize>,
    pub one: HashMap<(Role, usize), usize>, // 가운데 뼈는 좌우 값이 2
    pub chain: HashMap<Role, Vec<usize>>,
    pub fingers: [Vec<usize>; 2],
    pub root: Option<usize>,
    pub weapon_bone: Option<usize>,
    pub weapon: Weapon,
    pub quad: bool,
    pub base: Quat, // 모델 공간 → 계산 좌표계
    pub rest: Posed,
    pub h: f32,
    pub warnings: Vec<String>,
}

#[derive(Clone)]
pub struct Posed { pub l: Vec<Trs>, pub m: Vec<Mat4>, pub r: Vec<Quat> }
impl Posed {
    pub fn p(&self, i: usize) -> Vec3 { self.m[i].w_axis.truncate() }
}

impl Rig {
    pub fn build(g: &Glb, kind: &str, over: &BTreeMap<String, String>, weapon: Weapon) -> Res<Rig> {
        let mut nodes = g.nodes();
        let order = topo(&nodes);
        let skins = g.skins()?;
        let mut warnings = vec![];
        let mut joints: Vec<usize> = vec![];
        for s in &skins { for j in &s.joints { if !joints.contains(j) { joints.push(*j); } } }
        if joints.is_empty() { warnings.push("스킨(뼈에 묶인 메시)이 없어 노드 이름만으로 뼈를 찾습니다".into()); joints = order.clone(); }
        use_bind_pose(&mut nodes, &skins, &mut warnings);
        // 스킨에 없는 부모 뼈(루트 등)도 후보에 넣는다.
        let mut cand: Vec<usize> = order.iter().copied().filter(|i| joints.contains(i) || joints.iter().any(|j| nodes[*j].parent == Some(*i))).collect();
        cand.retain(|i| g.json["nodes"][*i]["mesh"].is_null());
        let mut hits: BTreeMap<(Role, usize), Vec<usize>> = BTreeMap::new();
        for &i in &cand {
            if over.values().any(|v| *v == nodes[i].name) { continue; }
            if let Some((r, s)) = classify(&nodes[i].name) { hits.entry((r, s.unwrap_or(2))).or_default().push(i); }
        }
        let mut forced: BTreeMap<(Role, usize), Vec<usize>> = BTreeMap::new();
        for (k, v) in over {
            let (r, s) = canon(k).ok_or(format!("bone_map의 역할 이름을 알 수 없습니다: {k}"))?;
            let i = nodes.iter().position(|n| n.name == *v).ok_or(format!("bone_map의 뼈가 모델에 없습니다: {v}"))?;
            forced.entry((r, s.unwrap_or(2))).or_default().push(i);
        }
        for (k, v) in forced { hits.insert(k, v); }
        for s in 0..2 {
            // 번호만 붙은 이름(Leg01, Leg02 / Foot01, Foot02)을 순서로 나눈다.
            for (a, b) in [(Thigh, Calf), (UpArm, LoArm)] {
                for (none, dup) in [(a, b), (b, a)] {
                    if !hits.contains_key(&(none, s)) && hits.get(&(dup, s)).map_or(0, |v| v.len()) >= 2 {
                        let v = hits.remove(&(dup, s)).unwrap();
                        hits.insert((a, s), vec![v[0]]);
                        hits.insert((b, s), vec![v[1]]);
                    }
                }
            }
            for (a, b) in [(Foot, Toe), (Hand, FToe)] {
                if !hits.contains_key(&(b, s)) { if let Some(v) = hits.get(&(a, s)).filter(|v| v.len() >= 2).cloned() { hits.insert((b, s), vec![v[1]]); } }
            }
            if !hits.contains_key(&(UpArm, s)) { if let Some(v) = hits.remove(&(Clav, s)) { hits.insert((UpArm, s), v); } }
        }
        let one: HashMap<(Role, usize), usize> = hits.iter().map(|(k, v)| (*k, v[0])).collect();
        let mut chain: HashMap<Role, Vec<usize>> = [Spine, Neck, Tail].iter().map(|r| (*r, hits.get(&(*r, 2)).cloned().unwrap_or_default())).collect();
        let anc = |mut i: usize, a: usize| -> bool { while let Some(p) = nodes[i].parent { if p == a { return true; } i = p; } false };
        let mut miss: Vec<String> = vec![];
        for (r, s) in std::iter::once((Hips, 2)).chain([Thigh, Calf, Foot, UpArm, LoArm, Hand].into_iter().flat_map(|r| [(r, 0), (r, 1)])) {
            if !one.contains_key(&(r, s)) { miss.push(role_name(r, s)); }
        }
        if !miss.is_empty() {
            let names: Vec<&str> = cand.iter().map(|i| nodes[*i].name.as_str()).collect();
            return Err(format!("필수 뼈를 찾지 못했습니다: {}\n작업 파일의 bone_map에 직접 적어 주세요. 예: \"bone_map\": {{\"{}\": \"모델의 뼈 이름\"}}\n모델의 뼈: {}", miss.join(", "), miss[0], names.join(", ")));
        }
        for s in 0..2 {
            for (a, b) in [(Thigh, Calf), (Calf, Foot), (UpArm, LoArm), (LoArm, Hand)] {
                if !anc(one[&(b, s)], one[&(a, s)]) { return Err(format!("{}이(가) {} 아래에 있지 않습니다. bone_map을 확인해 주세요", role_name(b, s), role_name(a, s))); }
            }
        }
        let hips = one[&(Hips, 2)];
        if let Some(c) = chain.get_mut(&Spine) { c.retain(|i| anc(*i, hips)); }
        let mut fingers = [vec![], vec![]];
        for s in 0..2 { fingers[s] = hits.get(&(Finger, s)).cloned().unwrap_or_default().into_iter().filter(|i| anc(*i, one[&(Hand, s)])).collect(); }
        let mut root = None;
        let mut i = hips;
        while let Some(p) = nodes[i].parent { if cand.contains(&p) { root = Some(p); } i = p; }

        let mut below = vec![vec![]; nodes.len()];
        for &i in &order { let mut a = Some(i); while let Some(k) = a { below[k].push(i); a = nodes[k].parent; } }
        let mut rig = Rig { nodes, below, order, joints, one, chain, fingers, root, weapon_bone: None, weapon, quad: false, base: Quat::IDENTITY, rest: Posed { l: vec![], m: vec![], r: vec![] }, h: 1., warnings };
        rig.refresh();
        let left = rig.rest.p(rig.b(Thigh, 0)) - rig.rest.p(rig.b(Thigh, 1));
        let left = Vec3::new(left.x, 0., left.z);
        if left.length() < 1e-5 { return Err("좌우 다리가 같은 위치에 있어 앞 방향을 알 수 없습니다".into()); }
        let left = left.normalize();
        rig.base = Quat::from_mat3(&Mat3::from_cols(left, Vec3::Y, left.cross(Vec3::Y))).inverse();
        rig.refresh();
        let hp = rig.rest.p(hips);
        let front = (rig.rest.p(rig.b(UpArm, 0)) + rig.rest.p(rig.b(UpArm, 1))) / 2. - hp;
        rig.quad = match kind { "biped" => false, "quadruped" => true, "auto" => front.z.abs() > front.y.abs(), k => return Err(format!("type은 auto, biped, quadruped 중 하나여야 합니다: {k}")) };
        rig.h = rig.rest.p(rig.b(Thigh, 0)).y - rig.floor();
        if rig.h <= 1e-4 { return Err("다리가 위쪽(Y)을 기준으로 서 있지 않습니다. 모델의 방향을 확인해 주세요".into()); }
        if rig.h > 4. || rig.h < 0.1 { rig.warnings.push(format!("골반 높이가 {:.2}m입니다. 단위가 미터가 아닐 수 있습니다", rig.h)); }
        Ok(rig)
    }
    pub fn b(&self, r: Role, s: usize) -> usize { self.one[&(r, s)] }
    pub fn get(&self, r: Role, s: usize) -> Option<usize> { self.one.get(&(r, s)).copied() }
    pub fn floor(&self) -> f32 {
        let mut y = f32::MAX;
        for r in [Foot, Toe] { for s in 0..2 { if let Some(i) = self.get(r, s) { y = y.min(self.rest.p(i).y); } } }
        y
    }
    pub fn refresh(&mut self) {
        let l: Vec<Trs> = self.nodes.iter().map(|n| n.rest).collect();
        let n = l.len();
        let mut p = Posed { l, m: vec![Mat4::IDENTITY; n], r: vec![Quat::IDENTITY; n] };
        self.update(&mut p);
        self.rest = p;
    }
    pub fn update(&self, p: &mut Posed) { self.refresh_nodes(p, &self.order); }
    fn refresh_nodes(&self, p: &mut Posed, list: &[usize]) {
        let b = Mat4::from_quat(self.base);
        for &i in list {
            let (pm, pr) = self.nodes[i].parent.map_or((b, self.base), |q| (p.m[q], p.r[q]));
            p.m[i] = pm * p.l[i].mat();
            p.r[i] = (pr * p.l[i].r).normalize();
        }
    }
    pub fn set(&self, p: &mut Posed, i: usize, pos: Option<Vec3>, rot: Quat) {
        let (pm, pr) = self.nodes[i].parent.map_or((Mat4::from_quat(self.base), self.base), |q| (p.m[q], p.r[q]));
        if let Some(x) = pos { p.l[i].t = pm.inverse().transform_point3(x); }
        p.l[i].r = (pr.inverse() * rot).normalize();
        self.refresh_nodes(p, &self.below[i]);
    }
    fn delta(&self, p: &mut Posed, i: usize, d: Quat) { let r = d * self.rest.r[i]; self.set(p, i, None, r); }

    /// 두 마디 IK. 중간 관절이 pole 방향으로 굽는다.
    pub fn ik(&self, p: &mut Posed, (u, l, e): (usize, usize, usize), target: Vec3, pole_rest: Vec3, pole: Vec3) {
        let r = &self.rest;
        let (a, b) = (r.p(l).distance(r.p(u)), r.p(e).distance(r.p(l)));
        let s = p.p(u);
        let mut d = target - s;
        let len = d.length().clamp((a - b).abs() + 0.02 * (a + b), 0.9995 * (a + b));
        d = d.normalize_or(-Vec3::Y);
        let n = d.cross(pole).normalize_or(d.any_orthonormal_vector());
        let side = n.cross(d);
        let c = ((a * a + len * len - b * b) / (2. * a * len)).clamp(-1., 1.);
        let mid = s + d * (a * c) + side * (a * (1. - c * c).sqrt());
        let end = s + d * len;
        let rn = (r.p(e) - r.p(u)).normalize().cross(pole_rest).normalize();
        for (i, rd, nd) in [(u, r.p(l) - r.p(u), mid - s), (l, r.p(e) - r.p(l), end - mid)] {
            let q = frame(nd, n) * frame(rd, rn).inverse() * r.r[i];
            self.set(p, i, None, q);
        }
    }
    pub fn pole_of(&self, u: usize, l: usize, e: usize, default: Vec3) -> Vec3 {
        let r = &self.rest;
        let d = (r.p(e) - r.p(u)).normalize();
        let v = r.p(l) - r.p(u);
        let off = v - d * v.dot(d);
        if off.length() > 0.06 * r.p(e).distance(r.p(u)) && off.normalize().dot(default) > 0.2 { off.normalize() } else { (default - d * default.dot(d)).normalize() }
    }
    pub fn thumb(&self, s: usize) -> (Vec3, Vec3) {
        let h = self.b(Hand, s);
        let r = &self.rest;
        let f = self.fingers[s].first().map_or(r.p(h) - r.p(self.b(LoArm, s)), |i| r.p(*i) - r.p(h)).normalize();
        let t = self.get(Thumb, s).map_or(Vec3::Z, |i| r.p(i) - r.p(h));
        // 엄지 뿌리는 손가락 쪽으로도 뻗어 있으므로 수직 성분만 쓴다.
        let t = (t - f * t.dot(f)).normalize_or(Vec3::Z);
        (f, if t.dot(Vec3::Z) < 0.1 && t.y < 0.3 { (Vec3::Z - f * f.z).normalize() } else { t })
    }
    /// 무기 뼈의 회전: Y=칼날(엄지) 방향, Z=총구(손가락) 방향
    pub fn weapon_rest(&self) -> Quat {
        let (f, t) = self.thumb(1);
        Quat::from_mat3(&Mat3::from_cols(t.cross(f), t, f))
    }

    pub fn apply(&self, a: &Pose) -> Posed {
        let r = &self.rest;
        let mut p = r.clone();
        let rf = Quat::from_rotation_y(a[MISC].x);
        let org = a[ROOT] * self.h;
        if let Some(i) = self.root { self.set(&mut p, i, Some(r.p(i) + org), rf * r.r[i]); }
        let hips = self.b(Hips, 2);
        let mut hp = rf * (r.p(hips) + a[HIPS] * self.h) + org;
        let hr = rf * eul(a[HIPS_R]);
        let tuck = a[HOLD].y;
        // 디딘 발이 닿지 않으면 골반을 낮춘다.
        let mut drop = 0f32;
        for s in 0..2 {
            let (t, c, f) = (self.b(Thigh, s), self.b(Calf, s), self.b(Foot, s));
            if a[FOOT + s].y > 0.02 || tuck > 0. { continue; }
            let top = hp + hr * (r.p(t) - r.p(hips));
            let to = self.ankle(a, s);
            let reach = 0.998 * (r.p(c).distance(r.p(t)) + r.p(f).distance(r.p(c)));
            let hd = Vec3::new(to.x - top.x, 0., to.z - top.z).length();
            if hd < reach { drop = drop.max((top.y - to.y) - (reach * reach - hd * hd).sqrt()); }
        }
        hp.y -= drop;
        self.set(&mut p, hips, Some(hp), hr * r.r[hips]);
        let ch = eul(a[CHEST_R]);
        let sp = &self.chain[&Spine];
        for (k, &i) in sp.iter().enumerate() { self.delta(&mut p, i, hr * Quat::IDENTITY.slerp(ch, (k + 1) as f32 / sp.len() as f32)); }
        let cr = if sp.is_empty() { hr } else { hr * ch };
        let head = rf * eul(a[HEAD_R]);
        let nk = &self.chain[&Neck];
        for (k, &i) in nk.iter().enumerate() { self.delta(&mut p, i, cr.slerp(head, (k + 1) as f32 / (nk.len() + 1) as f32)); }
        if let Some(i) = self.get(Head, 2) { self.delta(&mut p, i, head); }
        if let Some(i) = self.get(Jaw, 2) { self.delta(&mut p, i, head * Quat::from_rotation_x(a[MISC].y)); }
        let tl = &self.chain[&Tail];
        for (k, &i) in tl.iter().enumerate() { self.delta(&mut p, i, hr * eul(a[TAIL] * (k + 1) as f32 / tl.len() as f32)); }

        for s in 0..2 {
            self.leg(&mut p, a, s, rf, hp, hr, tuck);
            if self.quad { self.leg(&mut p, a, s + 2, rf, hp, hr, tuck); }
        }
        if !self.quad { for s in [1, 0] { self.arm(&mut p, a, s, rf, cr); } }
        p
    }

    /// 팔(0, 1)이나 다리(2, 3) 하나만 다시 계산한다. 나머지는 base를 그대로 쓴다.
    pub fn apply_limb(&self, base: &Posed, a: &Pose, g: usize) -> Posed {
        let mut p = base.clone();
        let rf = Quat::from_rotation_y(a[MISC].x);
        let hips = self.b(Hips, 2);
        let (hp, hr) = (p.p(hips), rf * eul(a[HIPS_R]));
        if g >= 2 { self.leg(&mut p, a, g - 2, rf, hp, hr, a[HOLD].y); }
        else if self.quad { self.leg(&mut p, a, g + 2, rf, hp, hr, a[HOLD].y); }
        else {
            let cr = if self.chain[&Spine].is_empty() { hr } else { hr * eul(a[CHEST_R]) };
            if g == 1 { self.arm(&mut p, a, 1, rf, cr); }
            if g == 0 || a[HOLD].x > 0. { self.arm(&mut p, a, 0, rf, cr); }
        }
        p
    }

    /// 다리가 닿는 범위에서 가능한 최대 보폭(다리 길이 단위)
    pub fn max_stride(&self) -> f32 {
        if !self.quad { return f32::MAX; }
        let r = &self.rest;
        let one = |a, b, c| {
            let (a, b, c) = (r.p(self.b(a, 0)), r.p(self.b(b, 0)), r.p(self.b(c, 0)));
            let (len, y) = (0.97 * (a.distance(b) + b.distance(c)), a.y - c.y - 0.05 * self.h);
            // 기본 자세에서 발이 엉덩이보다 앞이나 뒤에 있으면 그만큼 여유가 준다.
            (len * len - y * y).max(0.).sqrt() - (a.z - c.z).abs()
        };
        (one(Thigh, Calf, Foot).min(one(UpArm, LoArm, Hand)) * 2. / self.h).max(0.2)
    }

    /// 발가락 뼈가 없는 발의 기본 자세 접지점
    pub fn sole(&self, foot: usize) -> Vec3 {
        let an = self.rest.p(foot);
        Vec3::new(an.x, self.floor(), an.z + if self.quad { 0.02 } else { 0.13 } * self.h)
    }

    /// apply의 반대. 이미 있는 동작을 조절 가능한 자세 값으로 바꾼다.
    pub fn extract(&self, p: &Posed) -> Pose {
        let r = &self.rest;
        let d = |i: usize| p.r[i] * r.r[i].inverse();
        let ang = |q: Quat| { let (y, x, z) = q.to_euler(EulerRot::YXZ); Vec3::new(x, y, z) };
        let mut a = Pose([Vec3::ZERO; N]);
        let hips = self.b(Hips, 2);
        a[HIPS] = (p.p(hips) - r.p(hips)) / self.h;
        let hr = d(hips);
        a[HIPS_R] = ang(hr);
        let cr = self.chain[&Spine].last().map_or(hr, |i| d(*i));
        a[CHEST_R] = ang(hr.inverse() * cr);
        a[HEAD_R] = ang(self.get(Head, 2).map_or(cr, d));
        if let Some(t) = self.chain[&Tail].last() { a[TAIL] = ang(hr.inverse() * d(*t)); }
        if !self.quad {
            for s in 0..2 {
                let sg = if s == 0 { 1. } else { -1. };
                let (u, l, e) = (self.b(UpArm, s), self.b(LoArm, s), self.b(Hand, s));
                let len = r.p(l).distance(r.p(u)) + r.p(e).distance(r.p(l));
                let v = cr.inverse() * (p.p(e) - p.p(u)) / len;
                a[HAND + s] = Vec3::new(v.x * sg, v.y, v.z);
                let ax = p.p(e) - p.p(u);
                let m = p.p(l) - p.p(u);
                let o = cr.inverse() * (m - ax * (m.dot(ax) / ax.length_squared().max(1e-9))) / len;
                a[POLE + s] = if o.length() > 0.02 { let o = o.normalize(); Vec3::new(o.x * sg, o.y, o.z) } else { Vec3::new(0.35, -0.3, -1.) };
            }
            a[MISC].z = 0.8;
            if let Some(w) = self.weapon_bone { a[HOLD].z = 1.; a[WDIR] = p.r[w] * if self.weapon == Weapon::Rifle { Vec3::Z } else { Vec3::Y }; }
        }
        for k in 0..if self.quad { 4 } else { 2 } {
            let f = if k < 2 { self.b(Foot, k) } else { self.b(Hand, k - 2) };
            a[FOOT_R + k] = ang(d(f));
            let z = self.ankle(&a, k);
            a[FOOT + k] = (p.p(f) - z) / self.h;
        }
        a
    }

    fn ankle(&self, a: &Pose, k: usize) -> Vec3 {
        let r = &self.rest;
        let (f, t) = if k < 2 { (self.b(Foot, k), self.get(Toe, k)) } else { (self.b(Hand, k - 2), self.get(FToe, k - 2)) };
        let an = r.p(f);
        let fl = self.floor();
        // 좌우로 돌 때는 항상 발볼, 기울일 때는 뒤꿈치를 들면 발볼, 발끝을 들면 뒤꿈치가 중심이다.
        let ball = t.map_or(self.sole(f), |i| r.p(i));
        let fr = a[FOOT_R + k];
        let piv = if fr.x > 0. { ball } else { Vec3::new(an.x, fl, an.z - 0.03 * self.h) };
        let tilt = eul(Vec3::new(fr.x, 0., fr.z));
        Quat::from_rotation_y(a[MISC].x) * (ball + Quat::from_rotation_y(fr.y) * (piv - ball + tilt * (an - piv))) + a[FOOT + k] * self.h
    }

    #[allow(clippy::too_many_arguments)]
    fn leg(&self, p: &mut Posed, a: &Pose, k: usize, rf: Quat, hp: Vec3, hr: Quat, tuck: f32) {
        let r = &self.rest;
        let (u, l, e, toe, def) = if k < 2 { (self.b(Thigh, k), self.b(Calf, k), self.b(Foot, k), self.get(Toe, k), Vec3::Z) }
            else { let s = k - 2; (self.b(UpArm, s), self.b(LoArm, s), self.b(Hand, s), self.get(FToe, s), -Vec3::Z) };
        let fr = a[FOOT_R + k];
        let mut to = self.ankle(a, k);
        let mut rot = rf * eul(fr);
        let pr = self.pole_of(u, l, e, def);
        let mut pole = hr * Quat::from_rotation_y(fr.y) * pr;
        if tuck > 0. {
            let sx = r.p(u).x * 0.8 / self.h;
            to = to.lerp(hp + hr * (Vec3::new(sx, -0.42, 0.28) * self.h), tuck);
            rot = rot.slerp(hr * Quat::from_rotation_x(0.5), tuck);
            pole = pole.lerp(hr * pr, tuck);
        }
        if fr.z.abs() > 0.4 { pole = hr * pr; }
        self.ik(p, (u, l, e), to, pr, pole);
        self.set(p, e, None, rot * r.r[e]);
        if let Some(t) = toe {
            // 뒤꿈치만 든 동안 발가락은 바닥에 붙여 둔다.
            let flat = if fr.x > 0. { (1. - a[FOOT + k].y / 0.06).clamp(0., 1.) * (1. - tuck) } else { 0. };
            let q = rot.slerp(rf * Quat::from_rotation_y(fr.y), flat);
            self.set(p, t, None, q * r.r[t]);
        }
    }

    fn arm(&self, p: &mut Posed, a: &Pose, s: usize, rf: Quat, cr: Quat) {
        let r = &self.rest;
        let sg = if s == 0 { 1. } else { -1. };
        let mir = |v: Vec3| Vec3::new(v.x * sg, v.y, v.z);
        let (u, l, e) = (self.b(UpArm, s), self.b(LoArm, s), self.b(Hand, s));
        let len = r.p(l).distance(r.p(u)) + r.p(e).distance(r.p(l));
        let mut to = p.p(u) + cr * mir(a[HAND + s]) * len;
        let wd = (rf * a[WDIR]).normalize_or(Vec3::Z);
        let hold = a[HOLD].x;
        if s == 0 && hold > 0. {
            let g = p.p(self.b(Hand, 1));
            let at = if self.weapon == Weapon::Rifle { g + wd * 0.52 * len + rf * Vec3::Y * 0.02 * len } else { g - wd * 0.17 * len };
            to = to.lerp(at, hold);
        }
        let pr = self.pole_of(u, l, e, -Vec3::Z);
        let pole = cr * mir(a[POLE + s]);
        self.ik(p, (u, l, e), to, pr, pole);
        let use_w = if self.weapon == Weapon::None { 0. } else if s == 1 { a[HOLD].z } else if self.weapon == Weapon::Sword { hold } else { 0. };
        if use_w > 0. {
            let fd = (p.p(e) - p.p(l)).normalize();
            let (f, b) = if self.weapon == Weapon::Rifle {
                let up = (rf * Vec3::Y - wd * wd.dot(rf * Vec3::Y)).normalize_or(Vec3::Y);
                (wd, up)
            } else if s == 0 {
                // 왼손은 오른손이 정한 손잡이 방향을 그대로 따라간다.
                let h = self.b(Hand, 1);
                let b = p.r[h] * r.r[h].inverse() * self.thumb(1).1;
                let f = fd - Vec3::X * 0.7;
                ((f - b * f.dot(b)).normalize_or(fd), b)
            } else {
                // 손목이 꺾이지 않게 칼과 팔뚝 사이를 35도 이상 유지한다.
                let c = wd.dot(fd).clamp(-0.82, 0.82);
                let o = (wd - fd * wd.dot(fd)).normalize_or(cr * Vec3::Y);
                let b = (fd * c + o * (1. - c * c).sqrt()).normalize();
                ((fd - b * fd.dot(b)).normalize(), b)
            };
            let (rf_, rt) = self.thumb(s);
            let q = Quat::from_mat3(&Mat3::from_cols(b.cross(f), b, f)) * Quat::from_mat3(&Mat3::from_cols(rt.cross(rf_), rt, rf_)).inverse() * r.r[e];
            let cur = p.r[e];
            self.set(p, e, None, cur.slerp(q, use_w));
        }
        let c = a[MISC].z;
        if c > 0. {
            let (_, t) = self.thumb(s);
            let q = Quat::from_axis_angle(if s == 1 { t } else { -t }, c);
            for &i in &self.fingers[s] { p.l[i].r = (r.l[i].r * (r.r[i].inverse() * q * r.r[i])).normalize(); }
            self.refresh_nodes(p, &self.below[e]);
        }
    }

    /// 다른 골격의 동작을 역할 기준으로 옮긴다.
    pub fn retarget(&self, src: &Rig, f: &[Trs]) -> Posed {
        let mut sp = src.rest.clone();
        sp.l = f.to_vec();
        src.update(&mut sp);
        let (r, sr) = (&self.rest, &src.rest);
        let k = self.h / src.h;
        let mut p = r.clone();
        let d = |i: usize| sp.r[i] * sr.r[i].inverse();
        if let (Some(t), Some(s)) = (self.root, src.root) { self.set(&mut p, t, Some(r.p(t) + (sp.p(s) - sr.p(s)) * k), d(s) * r.r[t]); }
        let (t, s) = (self.b(Hips, 2), src.b(Hips, 2));
        self.set(&mut p, t, Some(r.p(t) + (sp.p(s) - sr.p(s)) * k), d(s) * r.r[t]);
        for role in [Spine, Neck, Tail] {
            let (a, b) = (&self.chain[&role], &src.chain[&role]);
            if b.is_empty() { continue; }
            for (n, &i) in a.iter().enumerate() {
                let j = ((n + 1) as f32 / a.len() as f32 * b.len() as f32).ceil() as usize - 1;
                self.delta(&mut p, i, d(b[j]));
            }
        }
        for role in [Head, Jaw] { if let (Some(i), Some(j)) = (self.get(role, 2), src.get(role, 2)) { self.delta(&mut p, i, d(j)); } }
        for s in 0..2 {
            for (role, next) in [(Clav, None), (UpArm, Some(LoArm)), (LoArm, Some(Hand)), (Hand, None), (Thigh, Some(Calf)), (Calf, Some(Foot)), (Foot, None), (Toe, None), (FToe, None)] {
                let (Some(i), Some(j)) = (self.get(role, s), src.get(role, s)) else { continue };
                // T자세와 A자세처럼 기본 자세가 다른 경우 팔다리 방향을 맞춘다.
                let dir = |g: &Rig, a: Role, b: Role| (g.rest.p(g.b(b, s)) - g.rest.p(g.b(a, s))).normalize();
                let fix = match (role, next) { (_, Some(n)) => Quat::from_rotation_arc(dir(self, role, n), dir(src, role, n)), (Hand, _) => Quat::from_rotation_arc(dir(self, LoArm, Hand), dir(src, LoArm, Hand)), _ => Quat::IDENTITY };
                self.set(&mut p, i, None, d(j) * fix * r.r[i]);
            }
            for (a, b, c, t) in [(Thigh, Calf, Foot, Toe), (UpArm, LoArm, Hand, FToe)] {
                if a == UpArm && !self.quad { continue; }
                let ids = (self.b(a, s), self.b(b, s), self.b(c, s));
                let end = src.b(c, s);
                let to = r.p(ids.2) + (sp.p(end) - sr.p(end)) * k;
                let ax = p.p(ids.2) - p.p(ids.0);
                let mid = p.p(ids.1) - p.p(ids.0);
                let pole = mid - ax * (mid.dot(ax) / ax.length_squared().max(1e-9));
                let def = if a == Thigh { Vec3::Z } else { -Vec3::Z };
                let pole = if pole.length() < 0.02 * self.h { p.r[ids.0] * r.r[ids.0].inverse() * def } else { pole };
                let keep = p.r[ids.2];
                let toe = self.get(t, s).map(|i| (i, p.r[i]));
                self.ik(&mut p, ids, to, self.pole_of(ids.0, ids.1, ids.2, def), pole);
                self.set(&mut p, ids.2, None, keep);
                if let Some((i, q)) = toe { self.set(&mut p, i, None, q); }
            }
        }
        p
    }

    pub fn ue_names(&self) -> Vec<(usize, String)> {
        let mut o = vec![];
        if let Some(r) = self.root { o.push((r, "root".to_string())); }
        for (&(r, s), &i) in &self.one {
            if !matches!(r, Spine | Neck | Tail | Finger | Thumb) { o.push((i, role_name(r, s))); }
        }
        for (r, n) in [(Spine, "spine"), (Neck, "neck"), (Tail, "tail")] { for (k, &i) in self.chain[&r].iter().enumerate() { o.push((i, format!("{n}_{:02}", k + 1))); } }
        for s in 0..2 {
            let mut cnt: HashMap<&str, usize> = HashMap::new();
            let th = self.get(Thumb, s).into_iter().flat_map(|t| self.order.iter().copied().filter(move |i| *i == t || self.under(*i, t)));
            for i in self.fingers[s].iter().copied().chain(th) {
                let n = tokens(&self.nodes[i].name).concat();
                let Some(k) = [("thumb", "thumb"), ("index", "index"), ("middle", "middle"), ("ring", "ring"), ("pinky", "pinky"), ("little", "pinky")].iter().find(|x| n.contains(x.0)) else { continue };
                let c = cnt.entry(k.1).or_default();
                *c += 1;
                if *c <= 3 { o.push((i, format!("{}_{:02}_{}", k.1, c, ["l", "r"][s]))); }
            }
        }
        o.sort();
        o
    }
    pub fn under(&self, mut i: usize, a: usize) -> bool { while let Some(p) = self.nodes[i].parent { if p == a { return true; } i = p; } false }
}

fn frame(d: Vec3, n: Vec3) -> Quat {
    let d = d.normalize();
    let n = (n - d * n.dot(d)).normalize_or(d.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(d, n, d.cross(n)))
}

pub fn role_name(r: Role, s: usize) -> String {
    let b = match r { Hips => "pelvis", Spine => "spine", Neck => "neck", Head => "head", Jaw => "jaw", Tail => "tail", Clav => "clavicle", UpArm => "upperarm", LoArm => "lowerarm", Hand => "hand", FToe => "front_toe", Thigh => "thigh", Calf => "calf", Foot => "foot", Toe => "ball", Finger => "finger", Thumb => "thumb" };
    match s { 0 => format!("{b}_l"), 1 => format!("{b}_r"), _ => b.into() }
}

/// 파일의 첫 자세가 바인드 자세와 다르면(동작 중간에 저장된 경우) 바인드 자세를 기준으로 쓴다.
fn use_bind_pose(nodes: &mut [Node], skins: &[Skin], warn: &mut Vec<String>) {
    let mut bind: HashMap<usize, Mat4> = HashMap::new();
    for s in skins { for (j, m) in s.joints.iter().zip(&s.ibm) { if m.determinant().abs() > 1e-20 { bind.entry(*j).or_insert(m.inverse()); } } }
    let mut fix = vec![];
    for (&j, m) in &bind {
        let Some(p) = nodes[j].parent.and_then(|p| bind.get(&p)) else { continue };
        let l = Trs::from_mat(&(p.inverse() * *m));
        if l.t.is_finite() && l.r.is_finite() && l.r.angle_between(nodes[j].rest.r) > 0.05 { fix.push((j, l)); }
    }
    if fix.len() >= 3 {
        warn.push(format!("저장된 자세가 바인드 자세와 달라 뼈 {}개의 기준 자세를 바인드 자세로 바꿨습니다", fix.len()));
        for (j, l) in fix { nodes[j].rest.r = l.r; nodes[j].rest.t = l.t; }
    }
}

/// 자세를 적용한 메시의 정점(계산 좌표계)
pub fn skin_verts(_: &Rig, skins: &[Skin], prims: &[Prim], p: &Posed) -> Vec<Vec<Vec3>> {
    let mats: Vec<Vec<Mat4>> = skins.iter().map(|s| s.joints.iter().zip(&s.ibm).map(|(j, m)| p.m[*j] * *m).collect()).collect();
    prims.iter().map(|q| match q.skin {
        Some(s) => q.pos.iter().enumerate().map(|(i, v)| {
            let mut o = Vec3::ZERO;
            for k in 0..4 { let w = q.weights[i][k]; if w > 0. { if let Some(m) = mats[s].get(q.joints[i][k] as usize) { o += m.transform_point3(*v) * w; } } }
            o
        }).collect(),
        None => { let m = p.m[q.node]; q.pos.iter().map(|v| m.transform_point3(*v)).collect() }
    }).collect()
}
