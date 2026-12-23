//! 정답을 아는 동작을 가상 카메라로 찍은 뒤, 영상만 보고 되찾은 동작이 정답과 얼마나 다른지 잰다.
use crate::fit::{self, Cam, Input};
use crate::glb::*;
use crate::rig::{Role::*, *};
use crate::video::Mask;
use crate::{demo, edit, motion, render};
use std::collections::BTreeMap;

pub struct Actor { pub rig: Rig, pub skins: Vec<Skin>, pub prims: Vec<Prim>, pub px: fit::Proxy, pub fine: fit::Proxy }
impl Actor {
    pub fn new(g: &Glb) -> Res<Actor> {
        let rig = Rig::build(g, "auto", &BTreeMap::new(), Weapon::None)?;
        let (skins, prims) = (g.skins()?, g.prims()?);
        let px = fit::Proxy::new(&rig, &skins, &prims, &[], 0.02)?;
        let fine = fit::Proxy::new(&rig, &skins, &prims, &[], 0.006)?;
        Ok(Actor { rig, skins, prims, px, fine })
    }
}
#[derive(Clone, Copy)]
pub struct Shot { pub yaw: f32, pub pitch: f32, pub delay: i32, pub wrong: bool, pub off: f32 }
pub const W: usize = 640;
pub const H: usize = 360;

/// 가상 카메라. 화면 높이의 절반 정도로 캐릭터가 보인다.
pub fn camera(a: &Actor, s: &Shot) -> Cam { Cam { yaw: s.yaw.to_radians(), pitch: s.pitch.to_radians(), inv: 1. / (4. * a.px.height), f: if a.rig.quad { 130. } else { 185. } / a.px.height, cx: W as f32 / 2., cy: 290., piv: 0. } }

pub fn film(a: &Actor, fr: &[Posed], s: &Shot, out: &mut dyn FnMut(render::Img)) {
    let ps: Vec<&Prim> = a.prims.iter().collect();
    let cam = camera(a, s);
    let n = fr.len() as i32;
    let at = fr[fr.len() / 2].p(a.rig.b(Hips, 2));
    for g in 0..n {
        let f = (g - s.delay).clamp(0, n - 1);
        // 잘못된 카메라는 시간 순서가 뒤집힌 다른 장면을 보여 준다.
        let f = if s.wrong { (n - 1 - f) * 3 % n } else { f };
        let mut v = skin_verts(&a.rig, &a.skins, &a.prims, &fr[f as usize]);
        for p in v.iter_mut().flatten() { p.x -= at.x; p.z -= at.z; }
        out(render::shot(&ps, &v, &cam, W, H));
    }
}

/// (팔다리 방향 오차(도), 엉덩이 기준 관절 위치 오차(cm), 가장 큰 관절별 오차)
pub fn error(a: &Rig, x: &[Posed], b: &Rig, y: &[Posed]) -> (f32, f32) {
    let mut parts = vec![((Hips, 2), (Head, 2))];
    for s in 0..2 { for (p, q) in [(UpArm, LoArm), (LoArm, Hand), (Thigh, Calf), (Calf, Foot)] { parts.push(((p, s), (q, s))); } }
    let hips = |r: &Rig, p: &Posed| p.p(r.b(Hips, 2));
    let (mut deg, mut pos, mut c) = (0., 0., 0);
    for (p, q) in x.iter().zip(y) {
        for (u, v) in &parts {
            let d = |r: &Rig, p: &Posed| (p.p(r.b(v.0, v.1)) - p.p(r.b(u.0, u.1))).normalize();
            deg += d(a, p).angle_between(d(b, q)).to_degrees();
            pos += ((p.p(a.b(v.0, v.1)) - hips(a, p)) / a.h).distance((q.p(b.b(v.0, v.1)) - hips(b, q)) / b.h);
            c += 1;
        }
    }
    (deg / c as f32, pos / c as f32 * b.h * 100.)
}

pub struct Score { pub start: f64, pub end: f64, pub deg: f32, pub cm: f32, pub delays: Vec<i64>, pub used: Vec<bool>, pub secs: f32 }

/// 가상 카메라로 찍은 윤곽
pub fn inputs(actor: &Actor, fr: &[Posed], shots: &[Shot]) -> Vec<Input> {
    shots.iter().enumerate().map(|(k, s)| {
        let mut masks = vec![];
        film(actor, fr, s, &mut |im| { let plain = |i: usize| { let c = (205. - 35. * (i / W) as f32 / H as f32) as u8; [c, c, c.saturating_sub(6)] }; masks.push(Mask::new(W, H, &im.px.iter().enumerate().map(|(i, p)| *p != plain(i)).collect::<Vec<_>>())); });
        Input { name: format!("cam{k}"), masks, yaw: Some(s.yaw + s.off), pitch: s.pitch, distance: None, shift: None }
    }).collect()
}

/// film한 배우와 맞출 캐릭터가 달라도 된다.
pub fn case(actor: &Actor, fr: &[Posed], who: &Actor, shots: &[Shot], skip: &str) -> Res<Score> {
    let inputs = inputs(actor, fr, shots);
    let t = std::time::Instant::now();
    let lib = fit::library(&who.rig, 30., skip, &[], shots.len() > 1);
    let o = fit::fit(&who.rig, &who.px, &who.fine, lib, &inputs, 15, 30., false)?;
    let secs = t.elapsed().as_secs_f32();
    if let Ok(d) = std::env::var("BENCH_IMAGES") {
        let _ = fit::compare(&who.rig, &who.px, &o, 8).save(&std::path::Path::new(&d).join(format!("{skip}{}.png", shots.iter().filter(|s| s.wrong).count())));
        println!("    {} {:?}", who.px.size(), o.report["cameras"].as_array().unwrap().iter().zip(&o.views).map(|(c, v)| format!("{} {} yaw {} pitch {} inv {:.2} f {:.1}/{:.1}", c["used"], c["match_percent"], c["yaw_deg"], c["pitch_deg"], v.cam.inv * who.px.height, v.cam.f * who.px.height, v.scale)).collect::<Vec<_>>());
    }
    let got: Vec<Posed> = o.poses.iter().map(|p| who.rig.apply(p)).collect();
    let (deg, cm) = error(&who.rig, &got, &actor.rig, fr);
    let c = o.report["cameras"].as_array().unwrap();
    Ok(Score { start: o.report["match_percent_start"].as_f64().unwrap(), end: o.report["match_percent"].as_f64().unwrap(), deg, cm, delays: c.iter().map(|c| c["delay_frames"].as_i64().unwrap()).collect(), used: c.iter().map(|c| c["used"].as_bool().unwrap()).collect(), secs })
}

/// 정답 동작. 기본 동작을 크기와 속도, 몸통과 팔의 각도까지 바꿔 자세 모음에 없는 동작으로 만든다.
pub fn truth(a: &Actor, m: &str) -> Vec<Posed> {
    let mo = motion::make(m, a.rig.quad, Weapon::None, 30., 1.1, 1.15, a.rig.max_stride()).unwrap();
    let mut fr: Vec<Posed> = mo.frames.iter().map(|f| a.rig.apply(f)).collect();
    while fr.len() < 24 { let k = fr.len(); fr.push(fr[k - 1].clone()); }
    let e: edit::Edit = serde_json::from_value(if a.rig.quad { serde_json::json!({"rotate": [{"bone": "head", "deg": [12, 15, 0]}, {"bone": "spine", "deg": [0, 8, 0]}]}) }
        else { serde_json::json!({"rotate": [{"bone": "spine", "deg": [6, 10, 0]}, {"bone": "upperarm_l", "deg": [-15, 0, 12]}, {"bone": "lowerarm_r", "deg": [-20, 0, 0]}]}) }).unwrap();
    edit::apply(&a.rig, fr, &e, 30., false).unwrap()
}

const V3: [Shot; 3] = [Shot { yaw: 0., pitch: 6., delay: 0, wrong: false, off: 0. }, Shot { yaw: 90., pitch: 4., delay: 2, wrong: false, off: 0. }, Shot { yaw: 45., pitch: 8., delay: -5, wrong: false, off: 0. }];

pub fn bench(files: &[&str]) -> Res<()> {
    println!("{:<26}{:>8}{:>8}{:>9}{:>9}{:>8}  박자  카메라", "테스트", "처음%", "최종%", "각도오차", "위치cm", "초");
    let (human, wolf) = (Actor::new(&demo::human())?, Actor::new(&demo::wolf())?);
    let mut all = vec![];
    let mut go = |n: String, actor: &Actor, fr: &[Posed], who: &Actor, shots: &[Shot], skip: &str| -> Res<()> {
        let s = case(actor, fr, who, shots, skip)?;
        let good: Vec<usize> = (0..shots.len()).filter(|k| !shots[*k].wrong).collect();
        let d = good.iter().filter(|k| **k > 0 && s.delays[**k] == (shots[**k].delay - shots[0].delay) as i64).count();
        let u = (0..shots.len()).all(|k| s.used[k] != shots[k].wrong);
        println!("{n:<26}{:>8.1}{:>8.1}{:>8.1}도{:>9.1}{:>8.2}  {d}/{}  {}", s.start, s.end, s.deg, s.cm, s.secs, good.len() - 1, if u { "맞음" } else { "틀림" });

        all.push((s.end, s.deg, d, good.len() - 1, u));
        Ok(())
    };
    let only = std::env::var("BENCH_ONLY").ok();
    if let Some(m) = &only { let a = if m.starts_with('w') { &wolf } else { &human }; let mut v = V3; match &m[..1] { "x" => v[2].wrong = true, "y" => v[1].wrong = true, "z" => v[0].wrong = true, "a" => { v[1].off = 5.; v[2].off = -5.; } "b" => { v[0].yaw = 20.; v[1].yaw = 200.; v[2].yaw = 290.; } _ => {} } let k = if m.starts_with('2') { 2 } else { 3 }; let m = &m[1..]; go(m.into(), a, &truth(a, m), a, &v[..k], m)?; }
    else if files.is_empty() {
        for m in ["walk", "run", "attack", "hit", "dodge_left", "jump_land"] { go(format!("human {m}"), &human, &truth(&human, m), &human, &V3, m)?; }
        for m in ["walk", "attack", "hit"] { go(format!("wolf {m}"), &wolf, &truth(&wolf, m), &wolf, &V3, m)?; }
        let mut bad = V3.to_vec();
        bad[2].wrong = true;
        for m in ["walk", "attack"] { go(format!("human {m} +wrong cam"), &human, &truth(&human, m), &human, &bad, m)?; }
        go("human attack 1 cam".into(), &human, &truth(&human, "attack"), &human, &V3[..1], "attack")?;
    }
    for f in files {
        let g = crate::load(std::path::Path::new(f), 30.)?;
        let act = Actor::new(&g)?;
        for c in g.clips(30.)?.iter().filter(|c| c.frames.len() > 12).take(8) {
            // 긴 동작은 가운데 3초만 쓴다.
            let n = c.frames.len();
            let k = n.saturating_sub(90) / 2;
            let src: Vec<Posed> = c.frames[k..(k + 90).min(n)].iter().map(|f| { let mut p = act.rig.rest.clone(); p.l = f.clone(); act.rig.update(&mut p); p }).collect();
            let name: String = c.name.chars().take(14).collect();
            go(format!("{name} (same body)"), &act, &src, &act, &V3, "")?;
            let who = if act.rig.quad { &wolf } else { &human };
            go(format!("{name} (other body)"), &act, &src, who, &V3, "")?;
        }
    }
    let n = all.len().max(1) as f64;
    println!("평균: 윤곽 일치 {:.1}%, 각도 오차 {:.1}도, 박자 {}/{}, 카메라 판단 {}/{}", all.iter().map(|a| a.0).sum::<f64>() / n, all.iter().map(|a| a.1 as f64).sum::<f64>() / n, all.iter().map(|a| a.2).sum::<usize>(), all.iter().map(|a| a.3).sum::<usize>(), all.iter().filter(|a| a.4).count(), all.len());
    Ok(())
}
