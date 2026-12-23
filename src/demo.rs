//! 테스트용 캐릭터와 무기를 만든다.
use crate::glb::{Glb, Trs};
use glam::{vec3 as v, Mat4, Vec3};
use serde_json::json;
use std::f32::consts::FRAC_PI_2;

#[derive(Default)]
struct Mesh { p: Vec<f32>, n: Vec<f32>, j: Vec<[u16; 4]>, w: Vec<f32>, i: Vec<u32> }
impl Mesh {
    /// a에서 b까지 이어지는 둥근 막대
    fn capsule(&mut self, a: Vec3, b: Vec3, ra: f32, rb: f32, flat: f32, joint: u16) {
        let d = (b - a).normalize_or(Vec3::Y);
        let hint = if d.x.abs() > 0.9 { Vec3::Z } else { Vec3::X };
        let x = (hint - d * hint.dot(d)).normalize();
        let z = x.cross(d);
        let (seg, base) = (12, (self.p.len() / 3) as u32);
        let mut rings = vec![];
        for k in 0..=4 { let t = (k as f32 / 4. - 1.) * FRAC_PI_2; rings.push((a + d * ra * t.sin(), ra * t.cos(), t.sin())); }
        for k in 0..=4 { let t = k as f32 / 4. * FRAC_PI_2; rings.push((b + d * rb * t.sin(), rb * t.cos(), t.sin())); }
        for (c, r, s) in &rings {
            for k in 0..seg {
                let t = k as f32 / seg as f32 * std::f32::consts::TAU;
                let o = x * t.cos() + z * t.sin() * flat;
                self.p.extend((*c + o * *r).to_array());
                self.n.extend(((x * t.cos() + z * t.sin() / flat) * (1. - s * s).max(0.).sqrt() + d * *s).normalize().to_array());
                self.j.push([joint, 0, 0, 0]);
                self.w.extend([1., 0., 0., 0.]);
            }
        }
        for r in 0..rings.len() as u32 - 1 { for k in 0..seg as u32 {
            let (q, n) = (base + r * seg as u32, (k + 1) % seg as u32);
            let (a, b, c, e) = (q + k, q + n, q + k + seg as u32, q + n + seg as u32);
            self.i.extend([a, c, b, b, c, e]);
        } }
    }
    fn prim(&self, g: &mut Glb, mat: usize, skin: bool) -> serde_json::Value {
        let mut a = json!({"POSITION":g.push_f32(&self.p,"VEC3",true),"NORMAL":g.push_f32(&self.n,"VEC3",false)});
        if skin { a["JOINTS_0"] = json!(g.push_joints(&self.j)); a["WEIGHTS_0"] = json!(g.push_f32(&self.w, "VEC4", false)); }
        json!({"attributes":a,"indices":g.push_u32(&self.i),"material":mat})
    }
}

type B = (String, Option<usize>, Vec3);
struct Sk(Vec<B>);
impl Sk {
    fn add(&mut self, n: &str, p: &str, x: Vec3) { let i = self.0.iter().position(|b| b.0 == p); self.0.push((n.into(), i, x)); }
    fn id(&self, n: &str) -> u16 { self.0.iter().position(|b| b.0 == n).unwrap_or_else(|| panic!("{n}")) as u16 }
    fn at(&self, n: &str) -> Vec3 { self.0[self.id(n) as usize].2 }
}

fn finish(sk: Sk, meshes: Vec<(Mesh, [f32; 4], &str)>, name: &str) -> Glb {
    let mut g = Glb::new();
    let mut ids = vec![];
    for (n, p, x) in &sk.0 {
        let t = *x - p.map_or(Vec3::ZERO, |p| sk.0[p].2);
        let i = g.add_node(n, p.map(|p| ids[p]), Trs { t, ..Default::default() });
        ids.push(i);
    }
    let ibm: Vec<Mat4> = sk.0.iter().map(|b| Mat4::from_translation(-b.2)).collect();
    let s = g.add_skin(&ids, &ibm);
    let prims = meshes.iter().map(|(m, c, n)| { let k = g.add_material(n, *c); m.prim(&mut g, k, true) }).collect();
    let m = g.add_mesh(name, prims);
    let n = g.add_node(name, None, Trs::default());
    g.json["nodes"][n]["mesh"] = json!(m);
    g.json["nodes"][n]["skin"] = json!(s);
    g
}

pub fn human() -> Glb {
    let mut s = Sk(vec![]);
    s.add("root", "", Vec3::ZERO);
    s.add("pelvis", "root", v(0., 0.98, 0.));
    let sp = [1.02, 1.09, 1.17, 1.26, 1.36];
    for (i, y) in sp.iter().enumerate() { s.add(&format!("spine_{:02}", i + 1), &if i == 0 { "pelvis".into() } else { format!("spine_{i:02}") }, v(0., *y, 0.)); }
    s.add("neck_01", "spine_05", v(0., 1.52, 0.)); s.add("neck_02", "neck_01", v(0., 1.57, 0.005)); s.add("head", "neck_02", v(0., 1.63, 0.01));
    for (q, c) in [(1., "l"), (-1., "r")] {
        let n = |b: &str| format!("{b}_{c}");
        // 언리얼 마네킹처럼 팔을 비스듬히 내린 A자세
        let d = v(0.72 * q, -0.694, 0.).normalize();
        let sh = v(0.17 * q, 1.46, 0.);
        s.add(&n("clavicle"), "spine_05", v(0.03 * q, 1.45, 0.02)); s.add(&n("upperarm"), &n("clavicle"), sh);
        s.add(&n("lowerarm"), &n("upperarm"), sh + d * 0.28 - Vec3::Z * 0.01); s.add(&n("hand"), &n("lowerarm"), sh + d * 0.54);
        for (f, z, l) in [("index", 0.03, 0.095), ("middle", 0.008, 0.1), ("ring", -0.014, 0.095), ("pinky", -0.034, 0.085)] {
            for k in 0..3 { s.add(&format!("{f}_{:02}_{c}", k + 1), &if k == 0 { n("hand") } else { format!("{f}_{k:02}_{c}") }, sh + d * (0.54 + l + 0.028 * k as f32) + Vec3::Z * z); }
        }
        for k in 0..3 { s.add(&format!("thumb_{:02}_{c}", k + 1), &if k == 0 { n("hand") } else { format!("thumb_{k:02}_{c}") }, sh + d * (0.565 + 0.025 * k as f32) + Vec3::Z * (0.03 + 0.018 * k as f32)); }
        s.add(&n("thigh"), "pelvis", v(0.095 * q, 0.93, 0.)); s.add(&n("calf"), &n("thigh"), v(0.1 * q, 0.5, 0.012));
        s.add(&n("foot"), &n("calf"), v(0.105 * q, 0.09, -0.02)); s.add(&n("ball"), &n("foot"), v(0.11 * q, 0.025, 0.12));
    }
    let (mut b, mut j) = (Mesh::default(), Mesh::default());
    let cap = |m: &mut Mesh, a: &str, to: Vec3, r: (f32, f32), f: f32| m.capsule(s.at(a), to, r.0, r.1, f, s.id(a));
    b.capsule(v(-0.05, 0.95, 0.), v(0.05, 0.95, 0.), 0.115, 0.115, 0.85, s.id("pelvis"));
    cap(&mut b, "spine_02", v(0., 1.17, 0.), (0.12, 0.125), 0.75);
    cap(&mut b, "spine_03", v(0., 1.26, 0.), (0.13, 0.145), 0.7);
    b.capsule(v(-0.07, 1.36, 0.), v(0.07, 1.36, 0.), 0.125, 0.125, 0.85, s.id("spine_05"));
    cap(&mut b, "neck_01", v(0., 1.63, 0.01), (0.052, 0.05), 1.);
    b.capsule(v(0., 1.67, 0.02), v(0., 1.74, 0.01), 0.085, 0.095, 1.05, s.id("head"));
    j.capsule(v(0., 1.685, 0.1), v(0., 1.665, 0.125), 0.018, 0.012, 1., s.id("head"));
    for c in ["l", "r"] {
        let n = |b: &str| format!("{b}_{c}");
        cap(&mut j, &n("clavicle"), s.at(&n("upperarm")), (0.05, 0.065), 1.);
        cap(&mut b, &n("upperarm"), s.at(&n("lowerarm")), (0.052, 0.04), 1.);
        cap(&mut j, &n("lowerarm"), s.at(&n("lowerarm")) + Vec3::Y * 0.001, (0.043, 0.043), 1.);
        cap(&mut b, &n("lowerarm"), s.at(&n("hand")), (0.041, 0.03), 1.);
        cap(&mut b, &n("hand"), s.at(&format!("middle_01_{c}")), (0.03, 0.036), 1.);
        for f in ["index", "middle", "ring", "pinky", "thumb"] { for k in 1..=3 {
            let a = format!("{f}_{k:02}_{c}");
            let to = if k < 3 { s.at(&format!("{f}_{:02}_{c}", k + 1)) } else { s.at(&a) * 2. - s.at(&format!("{f}_02_{c}")) };
            cap(&mut b, &a, to, (0.011, 0.01), 1.);
        } }
        cap(&mut b, &n("thigh"), s.at(&n("calf")), (0.085, 0.055), 1.);
        cap(&mut j, &n("calf"), s.at(&n("calf")) + Vec3::Y * 0.001, (0.058, 0.058), 1.);
        cap(&mut b, &n("calf"), s.at(&n("foot")), (0.056, 0.038), 1.);
        let f = s.at(&n("foot"));
        j.capsule(v(f.x, 0.04, f.z - 0.02), v(s.at(&n("ball")).x, 0.032, 0.11), 0.04, 0.032, 1.2, s.id(&n("foot")));
        j.capsule(v(s.at(&n("ball")).x, 0.026, 0.12), v(s.at(&n("ball")).x, 0.022, 0.17), 0.026, 0.022, 1.7, s.id(&n("ball")));
    }
    finish(s, vec![(b, [0.62, 0.64, 0.68, 1.], "body"), (j, [0.2, 0.45, 0.6, 1.], "joint")], "TestHuman")
}

pub fn wolf() -> Glb {
    let mut s = Sk(vec![]);
    s.add("root", "", Vec3::ZERO);
    s.add("pelvis", "root", v(0., 0.76, -0.42));
    s.add("spine_01", "pelvis", v(0., 0.77, -0.25)); s.add("spine_02", "spine_01", v(0., 0.77, -0.05)); s.add("spine_03", "spine_02", v(0., 0.78, 0.15));
    s.add("neck_01", "spine_03", v(0., 0.86, 0.38)); s.add("neck_02", "neck_01", v(0., 0.95, 0.48)); s.add("head", "neck_02", v(0., 1.04, 0.58)); s.add("jaw", "head", v(0., 1.0, 0.62));
    for k in 0..4 { s.add(&format!("tail_{:02}", k + 1), &if k == 0 { "pelvis".into() } else { format!("tail_{k:02}") }, v(0., 0.76 - 0.07 * k as f32, -0.56 - 0.11 * k as f32)); }
    for (q, c) in [(1., "l"), (-1., "r")] {
        let n = |b: &str| format!("{b}_{c}");
        s.add(&n("clavicle"), "spine_03", v(0.08 * q, 0.8, 0.27)); s.add(&n("upperarm"), &n("clavicle"), v(0.1 * q, 0.64, 0.36));
        s.add(&n("lowerarm"), &n("upperarm"), v(0.1 * q, 0.43, 0.24)); s.add(&n("hand"), &n("lowerarm"), v(0.1 * q, 0.12, 0.27)); s.add(&n("front_toe"), &n("hand"), v(0.1 * q, 0.03, 0.31));
        s.add(&n("thigh"), "pelvis", v(0.1 * q, 0.72, -0.42)); s.add(&n("calf"), &n("thigh"), v(0.11 * q, 0.44, -0.33));
        s.add(&n("foot"), &n("calf"), v(0.11 * q, 0.22, -0.56)); s.add(&n("ball"), &n("foot"), v(0.11 * q, 0.03, -0.49));
    }
    let (mut b, mut d) = (Mesh::default(), Mesh::default());
    b.capsule(v(0., 0.72, -0.44), v(0., 0.71, -0.3), 0.13, 0.13, 1., s.id("pelvis"));
    b.capsule(v(0., 0.71, -0.25), v(0., 0.7, -0.08), 0.13, 0.135, 1., s.id("spine_01"));
    b.capsule(v(0., 0.7, -0.05), v(0., 0.69, 0.12), 0.14, 0.16, 1., s.id("spine_02"));
    b.capsule(v(0., 0.7, 0.13), v(0., 0.72, 0.32), 0.165, 0.15, 1., s.id("spine_03"));
    b.capsule(v(0., 0.8, 0.36), v(0., 0.93, 0.48), 0.12, 0.1, 1., s.id("neck_01"));
    b.capsule(v(0., 0.94, 0.48), v(0., 1.02, 0.57), 0.095, 0.085, 1., s.id("neck_02"));
    b.capsule(v(0., 1.05, 0.6), v(0., 1.045, 0.66), 0.085, 0.07, 1., s.id("head"));
    b.capsule(v(0., 1.035, 0.7), v(0., 1.015, 0.84), 0.045, 0.03, 1., s.id("head"));
    d.capsule(v(0., 0.98, 0.66), v(0., 0.972, 0.82), 0.03, 0.02, 1., s.id("jaw"));
    for q in [1., -1.] { d.capsule(v(0.055 * q, 1.12, 0.58), v(0.07 * q, 1.2, 0.56), 0.03, 0.008, 1., s.id("head")); }
    for k in 1..=4 { let a = format!("tail_{k:02}"); let p = s.at(&a); b.capsule(p, p + v(0., -0.07, -0.11), 0.045, 0.04 - 0.005 * k as f32, 1., s.id(&a)); }
    for c in ["l", "r"] {
        let n = |b: &str| format!("{b}_{c}");
        for (a, t, r, r2) in [("clavicle", "upperarm", 0.08, 0.075), ("upperarm", "lowerarm", 0.07, 0.045), ("lowerarm", "hand", 0.042, 0.03), ("hand", "front_toe", 0.03, 0.03), ("thigh", "calf", 0.1, 0.06), ("calf", "foot", 0.055, 0.032), ("foot", "ball", 0.032, 0.03)] {
            b.capsule(s.at(&n(a)), s.at(&n(t)), r, r2, 1., s.id(&n(a)));
        }
        for t in ["front_toe", "ball"] { let p = s.at(&n(t)); d.capsule(p, p + Vec3::Z * 0.045, 0.03, 0.026, 1.3, s.id(&n(t))); }
    }
    finish(s, vec![(b, [0.42, 0.43, 0.46, 1.], "fur"), (d, [0.12, 0.12, 0.14, 1.], "dark")], "TestWolf")
}

/// 손잡이가 원점. 칼날은 +Y, 총구는 +Z 방향이다.
pub fn weapon(rifle: bool) -> Glb {
    let mut g = Glb::new();
    let (mut a, mut b) = (Mesh::default(), Mesh::default());
    if rifle {
        a.capsule(v(0., 0.05, -0.2), v(0., 0.06, 0.32), 0.028, 0.026, 1.4, 0);
        a.capsule(v(0., 0.07, 0.3), v(0., 0.07, 0.62), 0.012, 0.012, 1., 0);
        b.capsule(v(0., 0.03, 0.), v(0., -0.07, -0.02), 0.02, 0.02, 1., 0);
        b.capsule(v(0., 0.03, -0.2), v(0., 0.01, -0.34), 0.026, 0.04, 1., 0);
        b.capsule(v(0., 0.03, 0.12), v(0., -0.12, 0.15), 0.02, 0.02, 1., 0);
    } else {
        a.capsule(v(0., 0.08, 0.), v(0., 0.86, 0.), 0.02, 0.012, 0.3, 0);
        b.capsule(v(0., -0.18, 0.), v(0., 0.05, 0.), 0.014, 0.014, 1., 0);
        b.capsule(v(-0.045, 0.065, 0.), v(0.045, 0.065, 0.), 0.012, 0.012, 1., 0);
    }
    let (m, n) = (g.add_material("metal", if rifle { [0.16, 0.17, 0.2, 1.] } else { [0.85, 0.87, 0.92, 1.] }), g.add_material("grip", [0.3, 0.14, 0.08, 1.]));
    let p = vec![a.prim(&mut g, m, false), b.prim(&mut g, n, false)];
    let me = g.add_mesh("Weapon", p);
    let i = g.add_node("Weapon", None, Trs::default());
    g.json["nodes"][i]["mesh"] = json!(me);
    g
}
