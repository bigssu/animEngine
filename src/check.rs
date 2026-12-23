//! 결과를 수치로 검사한다. 경고만 하고 동작을 고치지는 않는다.
use crate::rig::{Posed, Rig, Role::*};
use glam::Vec3;
use serde_json::{json, Value};

pub const SLIDE: &str = "디딘 발이";
/// 허용하는 발 미끄러짐(cm/s). 캐릭터 크기에 비례한다.
pub fn slide_limit(h: f32) -> f32 { 25. * h.max(0.3) }

/// min_y: 프레임별 메시의 가장 낮은 높이
pub fn check(rig: &Rig, fr: &[Posed], min_y: &[f32], floor: f32, looped: bool, fps: f32) -> (Value, Vec<String>) {
    let mut w = vec![];
    let h = rig.h;
    let mut feet = vec![];
    for s in 0..2 {
        feet.push((rig.b(Foot, s), rig.get(Toe, s)));
        if rig.quad { feet.push((rig.b(Hand, s), rig.get(FToe, s))); }
    }
    let mut vel: Vec<Vec3> = vec![];
    for &(f, toe) in &feet {
        let rest = toe.map_or(rig.sole(f), |t| rig.rest.p(t));
        let at = |p: &Posed| toe.map_or(p.p(f) + p.r[f] * rig.rest.r[f].inverse() * (rest - rig.rest.p(f)), |t| p.p(t));
        let lim = rest.y + 0.012 * h;
        for k in fr.windows(2) {
            let (a, b) = (at(&k[0]), at(&k[1]));
            // 땅 가까이 스쳐 지나가는 발은 위아래로도 움직이므로 디딘 발에서 뺀다.
            if a.y < lim && b.y < lim && (b.y - a.y).abs() * fps < 0.12 * h { vel.push(Vec3::new(b.x - a.x, 0., b.z - a.z) * fps); }
        }
    }
    let med = |f: fn(&Vec3) -> f32| { let mut x: Vec<f32> = vel.iter().map(f).collect(); x.sort_by(f32::total_cmp); x.get(x.len() / 2).copied().unwrap_or(0.) };
    // 제자리 반복 동작의 디딘 발은 이동 속도만큼 일정하게 뒤로 가야 한다.
    let belt = if looped { Vec3::new(med(|v| v.x), 0., med(|v| v.z)) } else { Vec3::ZERO };
    let slide = vel.iter().map(|v| (*v - belt).length()).fold(0., f32::max) * 100.;
    let limit = slide_limit(h);
    if slide > limit { w.push(format!("{SLIDE} 최대 {slide:.0}cm/s로 미끄러집니다")); }
    let pen = (floor - min_y.iter().copied().fold(f32::MAX, f32::min)).max(0.) * 100.;
    if pen > 4. * h { w.push(format!("바닥을 {pen:.1}cm 뚫습니다")); }
    let seam = if looped { rig.joints.iter().map(|&j| fr[0].l[j].r.angle_between(fr[fr.len() - 1].l[j].r).to_degrees()).fold(0., f32::max) } else { 0. };
    if seam > 3. { w.push(format!("반복 이음새가 {seam:.1}도 어긋납니다")); }
    let (mut spin, mut who) = (0f32, 0);
    // 프레임 수를 높여도 같은 기준이 되도록 약 1/30초 동안의 회전을 잰다.
    let gap = ((fps / 30.).round() as usize).clamp(1, (fr.len() - 1).max(1));
    for i in gap..fr.len() { for &j in &rig.joints { let a = fr[i - gap].l[j].r.angle_between(fr[i].l[j].r).to_degrees() * fps / gap as f32; if a > spin { spin = a; who = j; } } }
    if spin > 2200. { w.push(format!("{} 뼈가 순간적으로 {spin:.0}도/초로 돕니다", rig.nodes[who].name)); }
    let mut bend = 0;
    if !rig.quad {
        for p in fr { for s in 0..2 {
            let (a, b, c) = (p.p(rig.b(Thigh, s)), p.p(rig.b(Calf, s)), p.p(rig.b(Foot, s)));
            let ax = c - a;
            let off = (b - a) - ax * ((b - a).dot(ax) / ax.length_squared().max(1e-9));
            // 무릎은 정강이에서 발끝 쪽으로 굽어야 한다.
            let fwd = p.r[rig.b(Foot, s)] * rig.rest.r[rig.b(Foot, s)].inverse() * Vec3::Z;
            let fwd = fwd - ax * (fwd.dot(ax) / ax.length_squared().max(1e-9));
            if off.length() > 0.05 * h && fwd.length() > 0.3 && off.normalize().dot(fwd.normalize()) < -0.2 { bend += 1; }
        } }
        if bend > 0 { w.push(format!("무릎이 {bend}번 반대로 꺾입니다")); }
    }
    // 팔꿈치는 위팔을 기준으로 뒤쪽을 향해 굽어야 한다.
    let mut elbow = 0;
    if !rig.quad {
        for p in fr { for s in 0..2 {
            let (u, l, e) = (rig.b(UpArm, s), rig.b(LoArm, s), rig.b(Hand, s));
            let ax = p.p(e) - p.p(u);
            let off = (p.p(l) - p.p(u)) - ax * ((p.p(l) - p.p(u)).dot(ax) / ax.length_squared().max(1e-9));
            let back = p.r[u] * rig.rest.r[u].inverse() * rig.pole_of(u, l, e, -Vec3::Z);
            if off.length() > 0.12 * rig.rest.p(u).distance(rig.rest.p(e)) && off.normalize().dot(back) < -0.5 { elbow += 1; }
        } }
        if elbow > 0 { w.push(format!("팔꿈치가 {elbow}번 반대로 꺾입니다")); }
    }
    let r = |x: f32| (x * 10.).round() / 10.;
    (json!({"speed_cm_s": r(belt.length() * 100.), "foot_slide_cm_s": r(slide), "floor_penetration_cm": r(pen), "loop_seam_deg": r(seam), "max_spin_deg_s": spin.round(), "knee_flips": bend, "elbow_flips": elbow}), w)
}
