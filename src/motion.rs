//! 수치로 동작을 만든다. 길이는 모두 다리 길이 비율이라 캐릭터 크기가 달라도 쓸 수 있다.
use crate::rig::*;
use glam::{Vec3, vec3 as v};
use std::f32::consts::{PI, TAU};

#[cfg_attr(not(test), allow(dead_code))]
pub struct Motion { pub name: String, pub frames: Vec<Pose>, pub looped: bool, pub speed: f32, pub root_motion: bool }

const D: f32 = PI / 180.;
fn deg(x: f32, y: f32, z: f32) -> Vec3 { v(x * D, y * D, z * D) }

pub const ALL: [&str; 12] = ["idle", "walk", "run", "attack", "hit", "death", "dodge_roll", "dodge_left", "dodge_right", "jump_start", "jump_loop", "jump_land"];

fn blank() -> Pose { Pose([Vec3::ZERO; N]) }

fn stand(quad: bool, w: Weapon) -> Pose {
    let mut p = blank();
    if quad { p[HIPS].y = -0.03; return p; }
    p[HIPS].y = -0.035;
    for s in 0..2 { p[HAND + s] = v(0.16, -0.95, 0.12); p[POLE + s] = v(0.35, -0.2, -1.); }
    p[MISC].z = 0.35;
    if w != Weapon::None {
        p[HOLD] = v(1., 0., 1.);
        p[MISC].z = 1.15;
        p[HIPS].y = -0.08;
        p[FOOT] = v(0.05, 0., 0.13);
        p[FOOT + 1] = v(-0.05, 0., -0.16);
        p[FOOT_R + 1].y = -25. * D;
        p[HIPS_R].y = -12. * D;
        p[POLE] = v(0.7, -0.8, -0.2);
        p[POLE + 1] = v(0.7, -0.8, -0.3);
    }
    match w {
        Weapon::Sword => { p[HAND + 1] = v(-0.22, -0.55, 0.5); p[WDIR] = v(0.12, 0.72, 0.68); }
        Weapon::Rifle => { p[HAND + 1] = v(-0.12, -0.5, 0.32); p[WDIR] = v(0.35, -0.35, 0.87); }
        _ => {}
    }
    p
}
fn guard(w: Weapon) -> Pose {
    let mut p = stand(false, w);
    match w {
        Weapon::None => {
            p[HIPS].y = -0.08;
            p[FOOT] = v(0.04, 0., 0.14); p[FOOT + 1] = v(-0.04, 0., -0.16); p[FOOT_R + 1].y = -25. * D;
            p[HAND] = v(-0.15, 0.05, 0.62); p[HAND + 1] = v(-0.15, -0.02, 0.45);
            p[POLE] = v(0.4, -1., -0.1); p[POLE + 1] = v(0.4, -1., -0.1);
            p[MISC].z = 1.3; p[HIPS_R].y = -18. * D; p[CHEST_R] = deg(6., 0., 0.);
        }
        Weapon::Rifle => { p[HAND + 1] = v(-0.1, -0.08, 0.42); p[WDIR] = v(0.02, 0., 1.); p[CHEST_R] = deg(5., -8., 0.); }
        _ => {}
    }
    p
}

/// 구간마다 단조 보간해 지나친 흔들림 없이 이어 준다. 발은 이동할 때 자동으로 들어 올린다.
fn keys(fps: f32, k: &[(f32, Pose)]) -> Vec<Pose> {
    let n = (k.last().unwrap().0 * fps).round() as usize;
    let h: Vec<f32> = k.windows(2).map(|w| w[1].0 - w[0].0).collect();
    (0..=n).map(|f| {
        let t = (f as f32 / fps).min(k.last().unwrap().0);
        let i = k.partition_point(|x| x.0 <= t).saturating_sub(1).min(k.len() - 2);
        let u = (t - k[i].0) / h[i];
        let mut o = blank();
        for c in 0..N * 3 {
            let g = |j: usize| k[j].1 .0[c / 3][c % 3];
            let s = |j: usize| (g(j + 1) - g(j)) / h[j];
            let m = |j: usize| -> f32 {
                if j == 0 || j == k.len() - 1 { return 0.; }
                let (a, b) = (s(j - 1), s(j));
                if a * b <= 0. { 0. } else { 2. * a * b / (a + b) }
            };
            let foot = (FOOT..FOOT_R + 4).contains(&(c / 3));
            let (ma, mb) = if foot { (0., 0.) } else { (m(i), m(i + 1)) };
            // 발은 먼저 떼고 나서 옮기고, 내려놓기 전에 멈춘다.
            let u = if !foot { u } else if c / 3 < FOOT_R && c % 3 == 1 { if g(i + 1) > g(i) { (u / 0.6).min(1.) } else { ((u - 0.4) / 0.6).max(0.) } } else if c / 3 < FOOT_R { ((u - 0.2) / 0.6).clamp(0., 1.) } else { u };
            let (u2, u3) = (u * u, u * u * u);
            o.0[c / 3][c % 3] = (2. * u3 - 3. * u2 + 1.) * g(i) + (u3 - 2. * u2 + u) * h[i] * ma + (3. * u2 - 2. * u3) * g(i + 1) + (u3 - u2) * h[i] * mb;
        }
        for s in 0..4 {
            let (a, b) = (k[i].1[FOOT + s], k[i + 1].1[FOOT + s]);
            let d = v(b.x - a.x, 0., b.z - a.z).length();
            if a.y < 0.02 && b.y < 0.02 { o[FOOT + s].y += (0.3 * d).clamp(0.03_f32.min(d), 0.12) * (PI * u).sin(); }
        }
        o
    }).collect()
}

struct Gait { t: f32, s: f32, duty: f32, lift: f32, phase: [f32; 4], strike: f32, off: f32, swing: f32 }

/// 한 발의 위치와 기울기. 디딘 동안 뒤로 가는 속도가 일정해야 미끄러지지 않는다.
fn foot(g: &Gait, ph: f32) -> (f32, f32, f32) {
    let ph = ph.rem_euclid(1.);
    if ph < g.duty {
        let u = ph / g.duty;
        let r = if u < 0.18 { -g.strike * (1. - u / 0.18) } else if u > 0.62 { let x = (u - 0.62) / 0.38; g.off * x * x } else { 0. };
        return (g.s * (0.5 - u), 0., r);
    }
    let w = 1. - g.duty;
    let u = (ph - g.duty) / w;
    let m = -g.s / g.duty * w;
    let (u2, u3) = (u * u, u * u * u);
    let z = (2. * u3 - 3. * u2 + 1.) * (-g.s / 2.) + (u3 - 2. * u2 + u) * m + (3. * u2 - 2. * u3) * (g.s / 2.) + (u3 - u2) * m;
    let e = u * u * (3. - 2. * u);
    (z, g.lift * (PI * u.powf(0.85)).sin().max(0.).powf(1.2), g.off + (-g.strike - g.off) * e + g.swing * (PI * u).sin())
}

fn locomotion(quad: bool, w: Weapon, run: bool, fps: f32, tm: f32, stride: f32, max_s: f32) -> (Vec<Pose>, f32) {
    let g = match (quad, run) {
        (false, false) => Gait { t: 1.05, s: 0.68, duty: 0.61, lift: 0.1, phase: [0., 0.5, 0., 0.], strike: 18. * D, off: 34. * D, swing: 8. * D },
        (false, true) => Gait { t: 0.68, s: 0.82, duty: 0.36, lift: 0.36, phase: [0., 0.5, 0., 0.], strike: 6. * D, off: 40. * D, swing: 45. * D },
        (true, false) => Gait { t: 1.1, s: 0.6, duty: 0.64, lift: 0.12, phase: [0., 0.5, 0.75, 0.25], strike: 0., off: 25. * D, swing: 25. * D },
        (true, true) => Gait { t: 0.5, s: 0.85, duty: 0.3, lift: 0.26, phase: [0., 0.9, 0.52, 0.42], strike: 0., off: 35. * D, swing: 40. * D },
    };
    let g = Gait { t: g.t * tm, s: (g.s * stride).min(max_s), ..g };
    let n = (g.t * fps).round().max(4.) as usize;
    let t = n as f32 / fps;
    let fr = (0..=n).map(|f| {
        let x = f as f32 / n as f32;
        let mut p = stand(quad, w);
        for k in 0..4 {
            let (z, y, r) = foot(&g, x - g.phase[k]);
            p[FOOT + k] = v(0., y, z);
            p[FOOT_R + k] = v(r, 0., 0.);
        }
        let (c1, s1, c2) = ((TAU * x).cos(), (TAU * x).sin(), (2. * TAU * x).cos());
        if quad {
            if run {
                p[HIPS] = v(0., -0.07 + 0.05 * (TAU * (x - 0.05)).sin(), 0.);
                p[HIPS_R] = deg(-9. * (TAU * (x - 0.12)).cos(), 0., 0.);
                p[CHEST_R] = deg(13. * (TAU * (x - 0.12)).cos(), 0., 0.);
                p[HEAD_R] = deg(4. * c1, 0., 0.);
                p[TAIL] = deg(14. + 12. * s1, 0., 0.);
            } else {
                p[HIPS] = v(0.015 * s1, -0.045 + 0.012 * c2, 0.);
                p[HIPS_R] = deg(0., 4. * c1, 3. * s1);
                p[CHEST_R] = deg(0., -7. * c1, -2. * s1);
                p[HEAD_R] = deg(6. + 3. * c2, 0., 0.);
                p[TAIL] = deg(0., 16. * s1, 0.);
            }
            return p;
        }
        // 걷기는 두 발이 닿을 때, 달리기는 디딘 발 중간에서 몸이 가장 낮다.
        let mid = g.duty / 2.;
        let bob = (2. * TAU * (x - mid)).cos();
        let sway = (TAU * (x - mid)).cos();
        let tw = (TAU * x).cos();
        let (b, l, y) = if run { (-0.10 - 0.035 * bob, 11., 12.) } else { (-0.055 + 0.018 * bob, 3., 6.) };
        p[HIPS] = v(if run { 0.01 } else { 0.022 } * sway, b, 0.);
        p[HIPS_R] = deg(l, -y * tw, if run { 3. } else { 2.5 } * -sway);
        p[CHEST_R] = deg(if run { 4. } else { 1. }, y * 2. * tw, if run { 3. } else { 2.5 } * sway);
        p[HEAD_R] = deg(if run { 3. } else { 1. }, 0., 0.);
        // 팔은 반대쪽 다리와 함께 앞뒤로 움직인다.
        for s in 0..2 {
            let q = if s == 0 { -tw } else { tw };
            p[HAND + s] = if run { v(0.05 - 0.12 * q.max(0.), -0.5 + 0.16 * q, 0.18 + 0.42 * q) } else { v(0.14, -0.93 + 0.05 * q * q, 0.1 + 0.3 * q) };
            p[POLE + s] = if run { v(0.35, -0.5, -1.) } else { v(0.25, -0.15, -1.) };
        }
        p[MISC].z = if run { 1. } else { 0.4 };
        match w {
            Weapon::Sword => {
                p[HOLD] = v(0., 0., 1.);
                p[MISC].z = 1.15;
                p[HAND + 1] = v(0.28, -0.82, -0.05 + if run { 0.12 } else { 0.1 } * tw);
                p[POLE + 1] = v(0.6, 0., -1.);
                p[WDIR] = v(-0.25, -0.45, -0.85);
            }
            Weapon::Rifle => {
                p[HOLD] = v(1., 0., 1.);
                p[MISC].z = 1.;
                p[HAND + 1] = v(-0.1, -0.5 + 0.02 * bob, 0.32);
                p[WDIR] = v(0.5, -0.25, 0.8);
                p[POLE] = v(0.7, -0.8, -0.2); p[POLE + 1] = v(0.7, -0.8, -0.3);
                p[CHEST_R].y *= 0.6;
            }
            _ => {}
        }
        p
    }).collect();
    (fr, g.s / (g.duty * t))
}

fn at(mut p: Pose, f: impl FnOnce(&mut Pose)) -> Pose { f(&mut p); p }
/// 루트와 발을 함께 옮긴다.
fn shift(p: &mut Pose, d: Vec3) { p[ROOT] += d; for k in 0..4 { p[FOOT + k] += d; } }

pub fn make(name: &str, quad: bool, w: Weapon, fps: f32, tm: f32, amp: f32, max_s: f32) -> Option<Motion> {
    let looped = matches!(name, "walk" | "run" | "idle" | "jump_loop");
    let mut speed = 0.;
    let base = stand(quad, w);
    let gd = if quad { base } else { guard(w) };
    let frames = match name {
        "walk" | "run" => { let (f, s) = locomotion(quad, w, name == "run", fps, tm, amp, max_s); speed = s; f }
        "idle" => {
            let n = (2.4 * tm * fps).round() as usize;
            (0..=n).map(|f| {
                let x = TAU * f as f32 / n as f32;
                let mut p = base;
                p[HIPS].y -= 0.008 * amp * (1. - x.cos()) * 0.5;
                p[CHEST_R] += deg(-1.8 * amp * x.sin(), 0., 0.);
                p[HEAD_R] += deg(1.2 * x.sin(), if quad { 6. * x.sin() } else { 0. }, 0.);
                p[HAND].y += 0.012 * x.sin(); p[HAND + 1].y += 0.012 * x.sin();
                p[TAIL] = deg(0., 14. * x.sin(), 0.);
                p
            }).collect()
        }
        _ => {
            let k: Vec<(f32, Pose)> = if quad { quad_keys(name, base, amp)? } else { biped_keys(name, base, gd, w, amp)? };
            let k: Vec<(f32, Pose)> = k.into_iter().map(|(t, p)| (t * tm, p)).collect();
            keys(fps, &k)
        }
    };
    let root_motion = frames.last().unwrap()[ROOT].length() > 1e-3;
    Some(Motion { name: name.into(), frames, looped, speed, root_motion })
}

fn biped_keys(name: &str, st: Pose, g: Pose, w: Weapon, amp: f32) -> Option<Vec<(f32, Pose)>> {
    let step = 0.5 * amp;
    Some(match name {
        "attack" => match w {
            Weapon::Sword => {
                let up = at(g, |p| { p[HAND + 1] = v(-0.05, 0.42, 0.42); p[WDIR] = v(-0.35, 0.55, -0.75); p[HIPS_R] = deg(-3., -24., 0.); p[CHEST_R] = deg(-8., -30., 0.); p[HIPS] = v(0., -0.09, -0.05); p[POLE + 1] = v(1., -0.2, 0.); });
                let mid = at(g, |p| { p[HAND + 1] = v(-0.3, 0., 0.84); p[WDIR] = v(0., 0.25, 0.97); p[HIPS_R] = deg(6., -2., 0.); p[CHEST_R] = deg(12., 2., 0.); p[HIPS] = v(0., -0.14, 0.12); p[ROOT].z = step * 0.8; p[FOOT].z += step; p[FOOT_R + 1].x = 22. * D; });
                let low = at(mid, |p| { p[HAND + 1] = v(-0.62, -0.62, 0.42); p[WDIR] = v(0.72, -0.55, 0.42); p[HIPS_R] = deg(9., 14., 0.); p[CHEST_R] = deg(20., 30., 0.); p[HIPS] = v(0., -0.18, 0.12); p[ROOT].z = step; p[FOOT_R + 1].x = 32. * D; });
                let hold = at(low, |p| { p[HAND + 1] = v(-0.64, -0.64, 0.38); p[HIPS].y = -0.19; });
                vec![(0., g), (0.3, up), (0.36, up), (0.46, mid), (0.55, low), (0.72, hold), (1.15, at(g, |p| shift(p, v(0., 0., step))))]
            }
            Weapon::Rifle => {
                let kick = at(g, |p| { p[HAND + 1].z -= 0.09; p[WDIR].y = 0.07; p[CHEST_R] += deg(-4., -2., 0.); p[HEAD_R].x = -2. * D; });
                vec![(0., g), (0.067, kick), (0.2, at(g, |p| p[HAND + 1].z -= 0.02)), (0.4, g)]
            }
            Weapon::None => {
                let pull = at(g, |p| { p[HAND + 1] = v(-0.02, -0.08, 0.3); p[CHEST_R] = deg(4., -16., 0.); p[HIPS_R].y = -26. * D; p[HIPS].z = -0.03; });
                let hit = at(g, |p| { p[HAND + 1] = v(-0.2, 0.06, 0.97); p[HAND] = v(-0.12, -0.05, 0.4); p[CHEST_R] = deg(10., 26., 0.); p[HIPS_R] = deg(4., 20., 0.); p[HIPS] = v(0., -0.11, 0.1); p[ROOT].z = step * 0.6; p[FOOT].z += step * 0.6; p[FOOT_R + 1] = deg(30., 5., 0.); });
                vec![(0., g), (0.18, pull), (0.32, hit), (0.4, hit), (0.8, at(g, |p| shift(p, v(0., 0., step * 0.6))))]
            }
        },
        "hit" => {
            let r = at(g, |p| { p[CHEST_R] = deg(-20. * amp, 14., 4.); p[HIPS_R] += deg(-7., 6., 0.); p[HEAD_R] = deg(-20., 10., 6.); p[HIPS] += v(0., -0.05, -0.1); p[HAND + 1] += v(0.12, -0.05, -0.05); if w == Weapon::None { p[HAND] += v(0.2, -0.1, -0.1); } });
            let s = at(g, |p| { p[CHEST_R] = deg(8., 4., 0.); p[HEAD_R] = deg(8., 0., 0.); p[HIPS].y -= 0.05; });
            vec![(0., g), (0.1, r), (0.2, r), (0.4, s), (0.7, g)]
        }
        "death" => {
            let loose = |p: &mut Pose| { p[HOLD] = v(0., 0., 1.); p[MISC].z = 0.6; p[WDIR] = v(-0.75, 0.15, 0.6); };
            let a = at(g, |p| { p[CHEST_R] = deg(-16., 10., 0.); p[HEAD_R] = deg(-18., 0., 0.); p[HIPS] += v(0., -0.05, -0.08); });
            let b = at(g, |p| { loose(p); p[CHEST_R] = deg(18., 0., 0.); p[HIPS_R] = deg(-12., 0., 0.); p[HEAD_R] = deg(15., 0., 0.); p[HIPS] = v(0., -0.5, -0.24); for s in 0..2 { p[HAND + s] = v(0.4, -0.7, 0.2); } p[FOOT_R + 1].x = 0.; });
            let c = at(b, |p| { p[HIPS] = v(0., -0.8, -0.46); p[HIPS_R] = deg(-48., 0., 0.); p[CHEST_R] = deg(16., 0., 3.); p[HEAD_R] = deg(-20., 0., 0.); p[FOOT] = v(0.07, 0., 0.24); p[FOOT + 1] = v(-0.08, 0., 0.12); for s in 0..2 { p[FOOT_R + s] = deg(-22., 0., 0.); p[HAND + s] = v(0.72, -0.45, 0.1); } });
            let d = at(c, |p| { p[HIPS] = v(0., -0.865, -0.5); p[HIPS_R] = deg(-88., 0., 0.); p[CHEST_R] = deg(0., 0., 4.); p[HEAD_R] = deg(-84., 14., 0.); for s in 0..2 { p[FOOT_R + s] = deg(-62., if s == 0 { 18. } else { -22. }, 0.); p[HAND + s] = v(0.72, -0.6, -0.08); p[POLE + s] = v(0.6, 0.3, -0.5); } p[WDIR] = v(-0.8, 0.02, 0.6); p[FOOT] = v(0.09, 0., 0.4); p[FOOT + 1] = v(-0.1, 0., 0.3); });
            vec![(0., g), (0.16, a), (0.55, b), (0.85, c), (1.1, d), (1.6, d)]
        }
        "dodge_roll" => {
            let l = 2.2 * amp;
            let arms = |p: &mut Pose| { p[HOLD].x = 0.; for s in 0..2 { p[HAND + s] = v(-0.05, -0.45, 0.5); } };
            let q = |z: f32, y: f32, a: f32, c: f32, t: f32| at(g, |p| { arms(p); shift(p, v(0., 0., z * l)); p[HIPS] = v(0., y - 1., 0.); p[HIPS_R] = deg(a, 0., 0.); p[CHEST_R] = deg(c, 0., 0.); p[HEAD_R] = deg(a + c + 25., 0., 0.); p[HOLD].y = t; p[WDIR] = v(-0.6, 0.1, 0.5); });
            let end = at(g, |p| { shift(p, v(0., 0., l)); p[HIPS_R].x = 360. * D; p[HEAD_R].x = 360. * D; });
            let rise = at(q(0.9, 0.6, 372., 20., 0.), |p| { shift(p, v(0., 0., 0.1 * l)); p[ROOT].z = 0.92 * l; p[HEAD_R].x = 375. * D; });
            vec![(0., g), (0.14, at(g, |p| { arms(p); p[HIPS] = v(0., -0.36, 0.12); p[HIPS_R] = deg(38., 0., 0.); p[CHEST_R] = deg(32., 0., 0.); p[HEAD_R] = deg(60., 0., 0.); })),
                (0.28, q(0.28, 0.62, 105., 55., 0.9)), (0.4, q(0.46, 0.58, 185., 60., 1.)), (0.53, q(0.64, 0.2, 265., 55., 1.)), (0.64, q(0.78, 0.3, 325., 50., 0.75)), (0.76, rise), (1., end)]
        }
        "dodge_left" | "dodge_right" => {
            let sg = if name == "dodge_left" { 1. } else { -1. };
            let d = v(sg * 0.95 * amp, 0., 0.);
            // 밀어내는 발이 뒤에 남고 이동 방향의 발이 먼저 나간다.
            let (lead, back) = if sg > 0. { (0, 1) } else { (1, 0) };
            let load = at(g, |p| { p[HIPS] += v(-0.04 * sg, -0.1, 0.); p[CHEST_R] += deg(8., 0., 6. * sg); });
            let fly = at(g, |p| { p[ROOT] = d * 0.5; p[HIPS].y = -0.13; p[HIPS_R] += deg(4., 0., -10. * sg); p[CHEST_R] += deg(8., 0., -4. * sg); p[FOOT + lead] += d * 0.95 + v(0., 0.09, 0.); p[FOOT + back] += d * 0.18 + v(0., 0.05, 0.); p[FOOT_R + back].x = 22. * D; });
            let land = at(g, |p| { p[ROOT] = d * 0.9; p[HIPS].y = -0.2; p[HIPS_R] += deg(6., 0., 5. * sg); p[CHEST_R] += deg(8., 0., 6. * sg); p[FOOT + lead] += d; p[FOOT + back] += d * 0.85 + v(0., 0.03, 0.); });
            // 뒤에 남은 발은 끌지 않고 들어서 옮긴 뒤 디딘다.
            let step = at(g, |p| { p[ROOT] = d * 0.97; p[HIPS].y = -0.13; p[HIPS_R] += deg(4., 0., 2. * sg); p[CHEST_R] += deg(4., 0., 3. * sg); p[FOOT + lead] += d; p[FOOT + back] += d * 0.96 + v(0., 0.075, 0.); p[FOOT_R + back].x = 14. * D; });
            vec![(0., g), (0.1, load), (0.24, fly), (0.36, land), (0.47, step), (0.62, at(g, |p| shift(p, d)))]
        }
        "jump_start" | "jump_loop" | "jump_land" => {
            let one = w != Weapon::None;
            let crouch = at(st, |p| { p[HIPS] = v(0., -0.28, -0.05); p[HIPS_R].x = 24. * D; p[CHEST_R] = deg(12., 0., 0.); if !one { for s in 0..2 { p[HAND + s] = v(0.15, -0.8, -0.35); } } });
            let push = at(st, |p| { p[HIPS] = v(0., 0.1, 0.02); for s in 0..2 { p[FOOT_R + s] = deg(48., 0., 0.); } if !one { for s in 0..2 { p[HAND + s] = v(0.15, 0.1, 0.7); } } });
            let air = |a: f32| at(st, |p| { p[HIPS] = v(0., 0.08, 0.); p[HIPS_R].x = 6. * D; p[CHEST_R] = deg(5. + a, 0., 0.); p[FOOT].z = 0.12; p[FOOT].y = 0.3; p[FOOT + 1].z = -0.16; p[FOOT + 1].y = 0.2; p[FOOT_R] = deg(18. + a, 0., 0.); p[FOOT_R + 1] = deg(38. + a, 0., 0.); if !one { for s in 0..2 { p[HAND + s] = v(0.5, -0.45 + a * 0.015, 0.4); } } });
            match name {
                "jump_start" => vec![(0., st), (0.16, crouch), (0.27, push), (0.45, air(0.))],
                "jump_loop" => vec![(0., air(0.)), (0.4, air(3.)), (0.8, air(0.))],
                _ => vec![(0., air(0.)), (0.1, at(st, |p| { p[HIPS].y = -0.1; p[HIPS_R].x = 10. * D; if !one { for s in 0..2 { p[HAND + s] = v(0.4, -0.6, 0.3); } } })), (0.22, crouch), (0.55, st)],
            }
        }
        _ => return None,
    })
}

fn quad_keys(name: &str, b: Pose, amp: f32) -> Option<Vec<(f32, Pose)>> {
    let l = 0.7 * amp;
    Some(match name {
        "attack" => {
            let crouch = at(b, |p| { p[HIPS] = v(0., -0.2, -0.16); p[HIPS_R].x = 5. * D; p[HEAD_R] = deg(-6., 0., 0.); p[TAIL] = deg(15., 0., 0.); });
            let bite = at(b, |p| { p[ROOT].z = l; p[HIPS] = v(0., -0.06, 0.12); p[HIPS_R].x = -7. * D; p[CHEST_R].x = 5. * D; p[HEAD_R] = deg(-12., 0., 0.); p[MISC].y = 38. * D; for k in 0..4 { p[FOOT + k].z = if k < 2 { l * 0.55 } else { l * 1.1 }; } });
            let shut = at(bite, |p| { p[MISC].y = 0.; p[HEAD_R] = deg(16., 0., 0.); p[HIPS] = v(0., -0.1, 0.1); });
            let shake = at(shut, |p| p[HEAD_R] = deg(14., 18., 12.));
            vec![(0., b), (0.28, crouch), (0.36, crouch), (0.52, bite), (0.6, shut), (0.72, shake), (1.1, at(b, |p| shift(p, v(0., 0., l))))]
        }
        "hit" => {
            let r = at(b, |p| { p[HIPS] = v(0.03, -0.12, -0.1); p[HIPS_R] = deg(-3., 5., 5.); p[CHEST_R] = deg(-4., 8., 4.); p[HEAD_R] = deg(-20., 24., 8.); p[TAIL] = deg(-20., 0., 0.); });
            vec![(0., b), (0.1, r), (0.2, r), (0.6, b)]
        }
        "death" => {
            let buckle = at(b, |p| { p[HIPS] = v(0., -0.3, 0.); p[HIPS_R] = deg(6., 0., 16.); p[HEAD_R] = deg(26., 0., 10.); });
            let lie = |r: f32, y: f32| at(b, |p| { p[HIPS] = v(-0.12 * r, y, 0.); p[HIPS_R] = deg(0., 0., 86. * r); p[CHEST_R] = deg(0., 0., 0.); p[HEAD_R] = deg(6., 0., 84. * r); p[TAIL] = deg(8., 0., 0.); for k in 0..4 { let up = k % 2 == 0; p[FOOT + k] = v(if up { 0.5 } else { 0.78 } * r, if up { 0.26 } else { 0.1 } * r, if k < 2 { -0.12 } else { 0.12 }); p[FOOT_R + k] = deg(0., 0., 80. * r); } });
            vec![(0., b), (0.3, buckle), (0.75, lie(1., -0.74)), (1.4, lie(1., -0.76))]
        }
        "dodge_roll" | "dodge_left" | "dodge_right" => {
            // 4족은 구르기 대신 뒤로 뛴다.
            let d = match name { "dodge_left" => v(0.8, 0., 0.), "dodge_right" => v(-0.8, 0., 0.), _ => v(0., 0., -1.) } * amp;
            let load = at(b, |p| { p[HIPS].y = -0.2; p[HEAD_R].x = 6. * D; p[HIPS] -= d * 0.06; });
            let fly = at(b, |p| { shift(p, d * 0.55); p[HIPS].y = 0.08; p[HIPS_R] = deg(if d.z < 0. { -8. } else { 0. }, 0., -7. * d.x); for k in 0..4 { p[FOOT + k].y = 0.16; p[FOOT_R + k].x = 25. * D; } });
            let land = at(b, |p| { shift(p, d); p[HIPS].y = -0.19; });
            vec![(0., b), (0.12, load), (0.28, fly), (0.42, land), (0.7, at(b, |p| shift(p, d)))]
        }
        "jump_start" | "jump_loop" | "jump_land" => {
            let crouch = at(b, |p| { p[HIPS] = v(0., -0.26, -0.08); p[HEAD_R].x = -8. * D; });
            let air = |a: f32| at(b, |p| { p[HIPS].y = 0.1; p[HIPS_R].x = (-8. + a) * D; p[HEAD_R].x = (-4. + a) * D; p[TAIL].x = (12. + 4. * a) * D; for k in 0..4 { let f = k >= 2; p[FOOT + k] = v(0., if f { 0.36 } else { 0.24 }, if f { 0.22 } else { -0.3 }); p[FOOT_R + k].x = if f { 55. } else { 35. } * D; } });
            match name {
                "jump_start" => vec![(0., b), (0.2, crouch), (0.45, air(0.))],
                "jump_loop" => vec![(0., air(0.)), (0.4, air(3.)), (0.8, air(0.))],
                _ => vec![(0., air(0.)), (0.14, at(b, |p| p[HIPS].y = -0.12)), (0.26, crouch), (0.6, b)],
            }
        }
        _ => return None,
    })
}
