mod check;
mod demo;
mod edit;
mod eval;
mod ext;
mod fbx;
mod fit;
mod glb;
mod motion;
mod render;
mod rig;
mod video;
#[cfg(test)]
mod tests;

use glam::{Mat4, Vec3};
use glb::{Clip, Glb, Res, Trs};
use rig::{Posed, Rig, Weapon};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const HELP: &str = "motion-tool: 화면 없이 명령어로 쓰는 3D 동작 제작 도구

  motion-tool demo <폴더>       테스트 캐릭터와 예제 작업 파일을 만듭니다
  motion-tool inspect <모델>    GLB/FBX의 뼈 짝짓기 결과를 JSON으로 보여줍니다
  motion-tool bench [동작파일]  정답을 아는 테스트 영상으로 정확도를 잽니다
  motion-tool run <작업.json>   동작을 만들고 GLB, 확인용 이미지, 검사 결과를 저장합니다";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    model: PathBuf,
    out: PathBuf,
    name: Option<String>,
    #[serde(rename = "type", default = "auto")]
    kind: String,
    #[serde(default)]
    weapon: String,
    weapon_file: Option<PathBuf>,
    #[serde(default)]
    motions: Vec<String>,
    #[serde(default)]
    params: BTreeMap<String, Param>,
    #[serde(default)]
    clips: Vec<ClipJob>,
    #[serde(default)]
    bone_map: BTreeMap<String, String>,
    #[serde(default = "yes")]
    rename_bones: bool,
    #[serde(default = "yes")]
    keep_clips: bool,
    #[serde(default = "yes")]
    sheets: bool,
    #[serde(default)]
    shadows: bool,
    #[serde(default)]
    videos: Vec<VideoJob>,
    #[serde(default)]
    edits: BTreeMap<String, edit::Edit>,
    #[serde(default)]
    render: bool,
    #[serde(default = "size640")]
    render_size: usize,
    #[serde(default)]
    physics_check: bool,
    #[serde(default = "ffmpeg")]
    ffmpeg: String,
    #[serde(default = "fps30")]
    fps: f32,
}
fn auto() -> String { "auto".into() }
fn yes() -> bool { true }
fn fps30() -> f32 { 30. }
fn ffmpeg() -> String { "ffmpeg".into() }
fn size640() -> usize { 640 }

/// 여러 방향에서 찍은 같은 동작
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VideoJob {
    name: String,
    views: Vec<ViewJob>,
    #[serde(default, rename = "loop")]
    looped: bool,
    #[serde(default)]
    in_place: bool,
    #[serde(default = "yes")]
    weapon_in_video: bool,
    #[serde(default = "half")]
    max_delay: f32,
    #[serde(default)]
    references: Vec<RefJob>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefJob { file: PathBuf, clip: Option<String>, #[serde(default)] bone_map: BTreeMap<String, String> }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewJob {
    file: PathBuf,
    yaw: Option<f32>,
    #[serde(default)]
    pitch: f32,
    distance: Option<f32>,
    delay_frames: Option<i32>,
    crop: Option<[f32; 4]>,
    trim: Option<[f32; 2]>,
    #[serde(default = "auto")]
    background: String,
    threshold: Option<f32>,
    src_fps: Option<f32>,
    #[serde(default)]
    remove_shadow: bool,
}
fn half() -> f32 { 0.5 }

#[derive(Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
struct Param { #[serde(default = "one")] time: f32, #[serde(default = "one")] amount: f32 }
fn one() -> f32 { 1. }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipJob {
    file: PathBuf,
    clip: Option<String>,
    name: Option<String>,
    #[serde(default, rename = "loop")]
    looped: bool,
    #[serde(default)]
    in_place: bool,
    #[serde(default)]
    bone_map: BTreeMap<String, String>,
}

fn load(p: &Path, fps: f32) -> Res<Glb> {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
        "glb" => Glb::parse(&std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?).map_err(|e| format!("{}: {e}", p.display())),
        "fbx" => { if !p.exists() { return Err(format!("파일이 없습니다: {}", p.display())); } fbx::load(p, fps) }
        _ => Err(format!("GLB 또는 FBX 파일만 읽을 수 있습니다: {}", p.display())),
    }
}
fn save(p: &Path, d: &[u8]) -> Res<()> { std::fs::write(p, d).map_err(|e| format!("{}: {e}", p.display())) }

fn inspect(p: &Path) -> Res<()> {
    let g = load(p, 30.)?;
    let clips = g.clips(30.)?;
    let mut o = json!({"file": p.display().to_string(), "nodes": g.nodes().len(), "clips": clips.iter().map(|c| json!({"name":c.name,"seconds":(c.frames.len()-1) as f32/c.fps})).collect::<Vec<_>>()});
    match Rig::build(&g, "auto", &BTreeMap::new(), Weapon::None) {
        Ok(r) => {
            o["type"] = json!(if r.quad { "quadruped" } else { "biped" });
            o["bones"] = json!(r.joints.len());
            o["hip_height_m"] = json!(r.h);
            o["bone_map"] = r.ue_names().into_iter().map(|(i, n)| (n, json!(r.nodes[i].name))).collect::<serde_json::Map<_, _>>().into();
            o["warnings"] = json!(r.warnings);
        }
        Err(e) => o["error"] = json!(e),
    }
    println!("{}", serde_json::to_string_pretty(&o).unwrap());
    if o["error"].is_string() { Err("뼈 짝짓기에 실패했습니다. 위의 error 내용을 확인해 주세요".into()) } else { Ok(()) }
}

/// 뼈대가 없는 모델에 뼈대를 넣고, 결과를 out에 남긴다.
fn add_skeleton(g: &Glb, job: &Job, out: &Path, stem: &str) -> Res<Glb> {
    let ns = g.nodes();
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for p in g.prims()? {
        let (mut m, mut i) = (ns[p.node].rest.mat(), p.node);
        while let Some(q) = ns[i].parent { m = ns[q].rest.mat() * m; i = q; }
        for v in &p.pos { let v = m.transform_point3(*v); lo = lo.min(v); hi = hi.max(v); }
    }
    // 키보다 앞뒤로 길면 네발짐승으로 본다.
    let quad = match job.kind.as_str() { "quadruped" => true, "biped" => false, _ => hi.z - lo.z > hi.y - lo.y };
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let t = ext::Temp::new()?;
    let (a, b) = (t.0.join("bare.glb"), out.join(format!("{stem}_rigged.glb")));
    g.write(&a)?;
    ext::rig(&a, quad, &b)?;
    load(&b, job.fps)
}

/// 언리얼 루트 모션에 필요한 루트 뼈와 무기 뼈를 준비한다.
fn prepare(g: &mut Glb, job: &Job, w: Weapon) -> Res<Rig> {
    let mk = |g: &Glb| Rig::build(g, &job.kind, &job.bone_map, w);
    let mut r = mk(g)?;
    let raw = |r: &Rig| -> Vec<Mat4> { let b = Mat4::from_quat(r.base.inverse()); r.rest.m.iter().map(|m| b * *m).collect() };
    if r.root.map_or(true, |i| r.rest.p(i).y - r.floor() > 0.4 * r.h) {
        let top = r.root.unwrap_or(r.b(rig::Role::Hips, 2));
        g.insert_bone("root", r.nodes[top].parent, Some(top), Trs::default(), &raw(&r))?;
        r = mk(g)?;
        r.warnings.push("루트 뼈가 없어 새로 추가했습니다".into());
    }
    if w != Weapon::None && !r.quad {
        let old = r.nodes.iter().position(|n| n.name == "weapon_r");
        let i = match old {
            Some(i) => i,
            None => {
                let h = r.b(rig::Role::Hand, 1);
                let e = r.b(rig::Role::LoArm, 1);
                let q = r.weapon_rest();
                let reach = r.rest.p(h).distance(r.rest.p(e)) * 0.3;
                let m = Mat4::from_rotation_translation(q, r.rest.p(h) + q * Vec3::Z * reach);
                let i = g.insert_bone("weapon_r", Some(h), None, Trs::from_mat(&(r.rest.m[h].inverse() * m)), &raw(&r))?;
                r = mk(g)?;
                i
            }
        };
        r.weapon_bone = Some(i);
    }
    Ok(r)
}

/// 파일 이름으로 쓸 수 있는지 확인한다. 폴더 구분자와 Windows에서 막힌 이름은 거절한다.
fn check_name(n: &str) -> Res<()> {
    let bad = n.is_empty() || n.len() > 200 || n.ends_with(['.', ' ']) || n.chars().any(|c| c.is_control() || "/\\:*?\"<>|".contains(c)) || reserved(n);
    if bad { Err(format!("파일 이름으로 쓸 수 없는 name입니다: \"{n}\". 폴더는 out에 적어 주세요")) } else { Ok(()) }
}
fn reserved(n: &str) -> bool {
    let b = n.split('.').next().unwrap_or("").trim().to_uppercase();
    ["CON", "PRN", "AUX", "NUL"].contains(&b.as_str()) || (b.len() == 4 && (b.starts_with("COM") || b.starts_with("LPT")) && b.as_bytes()[3].is_ascii_digit())
}
/// 확인용 이미지 파일 이름
fn safe(n: &str) -> String {
    let s: String = n.chars().map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { '_' }).collect();
    if reserved(&s) { s + "_" } else { s }
}
/// 언리얼과 Windows는 대소문자를 구분하지 않으므로 이름 비교에 쓰는 값
fn key(n: &str) -> String { safe(n).to_lowercase() }

/// 원본에 있던 동작과 새 동작의 이름이 겹치면 원본 쪽 이름을 바꾼다. (이전, 새 이름) 목록을 돌려준다.
fn rename_clashes(g: &mut Glb, new: &[String], count: usize) -> Vec<(String, String)> {
    if g.json["animations"].is_null() { return vec![]; }
    let mut used: std::collections::HashSet<String> = new.iter().map(|n| key(n)).collect();
    let all: Vec<String> = g.arr("animations").iter().take(count).enumerate().map(|(i, a)| a["name"].as_str().map_or(format!("clip_{i}"), String::from)).collect();
    let taken: std::collections::HashSet<String> = all.iter().map(|n| key(n)).collect();
    let mut out = vec![];
    for (i, old) in all.into_iter().enumerate() {
        let mut n = old.clone();
        let mut k = 1;
        while used.contains(&key(&n)) || (k > 1 && taken.contains(&key(&n))) {
            n = if k == 1 { format!("{old}_original") } else { format!("{old}_original{k}") };
            k += 1;
        }
        used.insert(key(&n));
        g.arr("animations")[i]["name"] = json!(n);
        if n != old { out.push((old, n)); }
    }
    out
}

/// 결과를 저장할 때 입력 파일을 덮어쓰게 되는지 확인한다.
fn guard_inputs(outputs: &[PathBuf], inputs: &[PathBuf]) -> Res<()> {
    let real: Vec<PathBuf> = inputs.iter().filter_map(|p| p.canonicalize().ok()).collect();
    for o in outputs {
        if o.canonicalize().is_ok_and(|c| real.contains(&c)) {
            return Err(format!("결과가 입력 파일을 덮어쓰게 됩니다: {}\nout에 다른 폴더를 적거나 name을 바꿔 주세요", o.display()));
        }
    }
    Ok(())
}

fn low(f: &[Vec<Vec3>]) -> f32 { f.iter().flatten().map(|v| v.y).fold(f32::MAX, f32::min) }

fn run(path: &Path) -> Res<()> {
    let t0 = std::time::Instant::now();
    let txt = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let job: Job = serde_json::from_str(txt.trim_start_matches('\u{feff}')).map_err(|e| format!("작업 파일 오류: {e}"))?;
    if !(1. ..=240.).contains(&job.fps) { return Err("fps는 1~240 사이여야 합니다".into()); }
    for (k, p) in &job.params {
        if !motion::ALL.contains(&k.as_str()) { return Err(format!("params에 모르는 동작이 있습니다: {k}")); }
        if !(0.2..=5.).contains(&p.time) || !(0. ..=3.).contains(&p.amount) { return Err(format!("{k}: time은 0.2~5, amount는 0~3 사이여야 합니다")); }
    }
    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let weapon = match job.weapon.as_str() { "" | "none" => Weapon::None, "sword" => Weapon::Sword, "rifle" => Weapon::Rifle, x => return Err(format!("weapon은 none, sword, rifle 중 하나여야 합니다: {x}")) };
    let out = dir.join(&job.out);
    let stem = match &job.name {
        Some(n) => { check_name(n)?; n.clone() }
        None => job.model.file_stem().unwrap_or_default().to_string_lossy().into(),
    };
    if weapon != Weapon::None && stem.eq_ignore_ascii_case("weapon") { return Err("weapon.glb는 무기 파일 이름으로 쓰입니다. name에 다른 이름을 적어 주세요".into()); }
    let mut inputs = vec![path.to_path_buf(), dir.join(&job.model)];
    inputs.extend(job.weapon_file.iter()
        .chain(job.clips.iter().map(|c| &c.file)).chain(job.videos.iter().flat_map(|v| v.views.iter().map(|w| &w.file).chain(v.references.iter().map(|r| &r.file)))).map(|p| dir.join(p)));
    let mut outputs = vec![out.join(format!("{stem}.glb")), out.join("report.json"), out.join("sheets"), out.join("renders"), out.join(format!("{stem}_rigged.glb"))];
    if weapon != Weapon::None { outputs.push(out.join("weapon.glb")); }
    guard_inputs(&outputs, &inputs)?;
    if !(64..=2160).contains(&job.render_size) { return Err("render_size는 64~2160 사이여야 합니다".into()); }
    let mut g = load(&dir.join(&job.model), job.fps)?;
    let auto_rig = g.skins()?.is_empty() && Rig::build(&g, &job.kind, &job.bone_map, weapon).is_err();
    if auto_rig { g = add_skeleton(&g, &job, &out, &stem)?; }
    let mut rig = prepare(&mut g, &job, weapon)?;
    if auto_rig { rig.warnings.push("모델에 뼈대가 없어 자동 생성했습니다. 어깨와 골반 주변이 자연스럽게 휘는지 확인해 주세요".into()); }
    if rig.quad { rig.weapon = Weapon::None; }
    let weapon = rig.weapon;
    if let Some(v) = job.videos.iter().find(|v| !(0. ..=5.).contains(&v.max_delay)) { return Err(format!("{}: max_delay는 0~5초 사이여야 합니다", v.name)); }
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;

    let wg = if weapon == Weapon::None { None } else {
        Some(match &job.weapon_file { Some(p) => load(&dir.join(p), 30.)?, None => demo::weapon(weapon == Weapon::Rifle) })
    };
    let (skins, prims) = (g.skins()?, g.prims()?);
    // 무기 메시는 무기 뼈 기준의 정점으로 미리 바꿔 둔다.
    let mut wp = vec![];
    if let Some(w) = &wg {
        let ns = w.nodes();
        for mut p in w.prims()? {
            let (mut m, mut i) = (ns[p.node].rest.mat(), p.node);
            while let Some(q) = ns[i].parent { m = ns[q].rest.mat() * m; i = q; }
            for v in &mut p.pos { *v = m.transform_point3(*v); }
            p.skin = None;
            wp.push(p);
        }
    }
    let floor = low(&rig::skin_verts(&rig, &skins, &prims, &rig.rest));
    let floor = if floor == f32::MAX { rig.floor() } else { floor };

    let raw = if g.json["animations"].is_null() { 0 } else { g.arr("animations").len() };
    if !job.keep_clips { g.json.as_object_mut().unwrap().remove("animations"); }
    let raw = if job.keep_clips { raw } else { 0 };
    let ps: Vec<&glb::Prim> = prims.iter().chain(&wp).collect();
    let mut which = rig.joints.clone();
    if let Some(r) = rig.root { if !which.contains(&r) { which.push(r); } }
    let sheets = out.join("sheets");
    let skin = |p: &Posed| rig::skin_verts(&rig, &skins, &prims, p);
    let list: Vec<String> = if job.motions.iter().any(|m| m == "all") { motion::ALL.iter().map(|s| s.to_string()).collect() } else { job.motions.clone() };
    let mut names: Vec<String> = vec![];
    let mut rep = vec![];
    let mut warned = 0;
    let total = list.len() + job.clips.len() + job.videos.len();
    if total == 0 { return Err("motions, clips, videos 가운데 하나에는 만들 동작을 적어 주세요".into()); }
    let same = |names: &[String], n: &str| names.iter().find(|x| key(x) == key(n)).map_or(Ok(()), |d| Err(format!("동작 이름이 겹칩니다(대소문자는 구분하지 않습니다): {d}, {n}. name으로 다른 이름을 지정해 주세요")));
    // 오래 걸리는 계산을 하기 전에 알 수 있는 이름부터 확인한다.
    let known: Vec<String> = list.iter().chain(job.clips.iter().filter_map(|c| c.name.as_ref())).chain(job.videos.iter().map(|v| &v.name)).cloned().collect();
    for (i, n) in known.iter().enumerate() { same(&known[..i], n)?; }
    for (n, e) in &job.edits { e.check(&rig).map_err(|x| format!("{n}: {x}"))?; }
    let has_edits = |names: &[String]| job.edits.keys().find(|n| !names.contains(n)).map_or(Ok(()), |n| Err(format!("edits에 적은 동작이 없습니다: {n}. 만드는 동작: {}", names.join(", "))));
    // 파일에 든 이름을 쓰는 동작이 있으면 그 파일을 읽은 뒤에, 영상을 분석하기 전에 확인한다.
    let named = job.clips.iter().all(|c| c.name.is_some());
    if named { has_edits(&known)?; }
    if job.sheets || job.shadows || !job.videos.is_empty() { std::fs::create_dir_all(&sheets).map_err(|e| e.to_string())?; }
    let mut extra: Vec<Vec<Posed>> = vec![];

    // 동작을 하나씩 만들고 저장해 메모리에 쌓아 두지 않는다.
    for k in 0..total {
        if !named && k == list.len() + job.clips.len() { has_edits(&names.iter().chain(job.videos.iter().map(|v| &v.name)).cloned().collect::<Vec<_>>())?; }
        let w = if k < list.len() { generated(&job, &rig, &list[k], floor, &skin)? }
            else if k < list.len() + job.clips.len() { imported(&job, &rig, &job.clips[k - list.len()], &dir)? }
            else { filmed(&job, &rig, &job.videos[k - list.len() - job.clips.len()], &dir, &mut extra, (&skins, &prims, &wp), &sheets)? };
        let Work { name, mut fr, looped, root_motion, source, mut warn, video } = w;
        same(&names, &name)?;
        let auto_grip = source.is_some() && weapon == Weapon::Rifle;
        match job.edits.get(&name) {
            Some(e) => { fr = edit::apply(&rig, fr, e, job.fps, auto_grip).map_err(|x| format!("{name}: {x}"))?; }
            None if auto_grip => fr = edit::apply(&rig, fr, &Default::default(), job.fps, true)?,
            None => {}
        }
        let min: Vec<f32> = fr.iter().map(|p| low(&skin(p))).collect();
        let (mut v, more) = check::check(&rig, &fr, &min, floor, looped, job.fps);
        warn.extend(more);
        if let Some(s) = source {
            // 원본부터 미끄러지는 동작은 옮기면서 생긴 문제가 아니므로 경고하지 않고 수치만 남긴다.
            v["source_foot_slide_cm_s"] = json!((s * 10.).round() / 10.);
            if v["foot_slide_cm_s"].as_f64().unwrap_or(0.) as f32 <= s * 1.25 + check::slide_limit(rig.h) { warn.retain(|w| !w.starts_with(check::SLIDE)); }
        }
        warned += warn.len();
        let ok = video.as_ref().map_or(String::new(), |v| format!("  윤곽 일치 {}%", v["match_percent"]));
        println!("{} {name:<12} {:.2}초{ok}{}", if warn.is_empty() { "[통과]" } else { "[경고]" }, (fr.len() - 1) as f32 / job.fps, if warn.is_empty() { String::new() } else { format!("  {}", warn.join(", ")) });
        v["name"] = json!(name);
        v["seconds"] = json!((fr.len() - 1) as f32 / job.fps);
        v["loop"] = json!(looped);
        v["root_motion"] = json!(root_motion);
        v["warnings"] = json!(warn);
        if let Some(x) = video { v["video"] = x; }
        rep.push(v);
        g.add_clip(&Clip { name: name.clone(), fps: job.fps, frames: fr.iter().map(|p| p.l.clone()).collect() }, &which);
        if job.shadows {
            let n = 8.min(fr.len());
            let sel: Vec<_> = (0..n).map(|k| {
                let i = if looped { k * (fr.len() - 1) / n } else { k * (fr.len() - 1) / (n - 1).max(1) };
                let mut f = skin(&fr[i]);
                if let Some(b) = rig.weapon_bone { for p in &wp { f.push(p.pos.iter().map(|x| fr[i].m[b].transform_point3(*x)).collect()); } }
                let r = rig.root.map_or(Vec3::ZERO, |r| fr[i].p(r));
                for v in f.iter_mut().flatten() { v.x -= r.x; v.z -= r.z; v.y -= floor; }
                f
            }).collect();
            render::shadows(&ps, &sel, 240).save_shadow(&sheets.join(format!("{}_shadow.png", safe(&name))))?;
        }
        names.push(name);
    }
    if !named { has_edits(&names)?; }
    for (a, b) in rename_clashes(&mut g, &names, raw) { rig.warnings.push(format!("모델에 있던 동작 \"{a}\"의 이름이 겹쳐 \"{b}\"(으)로 바꿨습니다")); }
    if job.rename_bones {
        for (i, n) in rig.ue_names() {
            let ns = g.arr("nodes");
            if let Some(k) = ns.iter().position(|x| x["name"] == json!(n)).filter(|k| *k != i) { ns[k]["name"] = json!(format!("{n}_old")); }
            ns[i]["name"] = json!(n);
        }
    }
    g.write(&out.join(format!("{stem}.glb")))?;
    if let Some(w) = &wg { save(&out.join("weapon.glb"), &w.to_bytes())?; }
    if job.render || job.sheets || job.physics_check {
        // 무기까지 함께 보이도록 무기 메시를 붙인 임시 모델을 그린다.
        if let (Some(b), false) = (rig.weapon_bone, wp.is_empty()) {
            for p in &wp {
                let flat: Vec<f32> = p.pos.iter().flat_map(|v| v.to_array()).collect();
                let (a, i) = (g.push_f32(&flat, "VEC3", true), g.push_u32(&p.idx));
                let m = g.add_material("weapon", [p.color[0], p.color[1], p.color[2], 1.]);
                let me = g.add_mesh("weapon", vec![json!({"attributes": {"POSITION": a}, "indices": i, "material": m})]);
                let n = g.add_node("weapon_preview", Some(b), Trs::default());
                g.arr("nodes")[n]["mesh"] = json!(me);
            }
        }
        let t = ext::Temp::new()?;
        let model = t.0.join("preview.glb");
        g.write(&model)?;
        let d = out.join("renders");
        if job.render { std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?; }
        // 확인용 자료를 만들지 못해도 동작 파일은 이미 저장되었으므로 경고만 한다.
        for (n, v) in names.iter().zip(&mut rep) {
            let mut bad = |what: &str, e: String| { println!("[경고] {n} {what} 만들지 못했습니다: {e}"); warned += 1; };
            if job.sheets {
                let made = ["game", "side"].iter().enumerate().try_for_each(|(k, view)| ext::sheet(&model, n, job.fps, view, rig.base.inverse() * Vec3::Z, 320, &t.0.join(format!("{k}.png")))).and_then(|_| render::stack(&t.0.join("0.png"), &t.0.join("1.png"), &sheets.join(format!("{}.png", safe(n)))));
                if let Err(e) = made { bad("이미지를", e); }
            }
            if job.physics_check { match ext::score(&model, n, v["loop"] == true) { Ok(x) => v["physics"] = x, Err(e) => bad("물리 검사를", e) } }
            if job.render { if let Err(e) = ext::film(&model, n, job.render_size, &d.join(format!("{}.mp4", safe(n)))) { bad("영상을", e); } }
        }
    }
    let secs = t0.elapsed().as_secs_f32();
    let full = json!({"model": job.model, "type": if rig.quad {"quadruped"} else {"biped"}, "hip_height_m": rig.h, "seconds_taken": secs, "model_warnings": rig.warnings, "motions": rep});
    save(&out.join("report.json"), serde_json::to_string_pretty(&full).unwrap().as_bytes())?;
    for w in &rig.warnings { println!("[참고] {w}"); }
    println!("완료: 동작 {total}개, 경고 {warned}개, {secs:.2}초 → {}", out.display());
    Ok(())
}

/// 만들어진 동작 하나. source는 가져온 동작의 원본이 이미 미끄러지는 정도(다리 길이 비율로 환산)
struct Work { name: String, fr: Vec<Posed>, looped: bool, root_motion: bool, source: Option<f32>, warn: Vec<String>, video: Option<Value> }

fn generated(job: &Job, rig: &Rig, m: &str, floor: f32, skin: &dyn Fn(&Posed) -> Vec<Vec<Vec3>>) -> Res<Work> {
    let weapon = rig.weapon;
    let p = job.params.get(m).copied().unwrap_or(Param { time: 1., amount: 1. });
    let mut mo = motion::make(m, rig.quad, weapon, job.fps, p.time, p.amount, rig.max_stride()).ok_or(format!("모르는 동작입니다: {m}\n사용할 수 있는 동작: {}", motion::ALL.join(", ")))?;
    let mut fr: Vec<Posed> = mo.frames.iter().map(|f| rig.apply(f)).collect();
    // 몸이 바닥에 닿는 동작은 체형마다 두께가 달라, 뚫린 만큼 골반을 올린다.
    if m == "death" || m == "dodge_roll" {
        for _ in 0..2 {
            let d: Vec<f32> = fr.iter().map(|p| (floor - low(&skin(p))).max(0.) / rig.h).collect();
            if d.iter().all(|x| *x < 0.005) { break; }
            let n = d.len();
            let wide: Vec<f32> = (0..n).map(|i| d[i.saturating_sub(2)..(i + 3).min(n)].iter().copied().fold(0., f32::max)).collect();
            for i in 1..n {
                let w = &wide[i.saturating_sub(2)..(i + 3).min(n)];
                mo.frames[i][rig::HIPS].y += w.iter().sum::<f32>() / w.len() as f32;
                fr[i] = rig.apply(&mo.frames[i]);
            }
        }
    }
    // 꼬리가 길어 바닥에 닿는 체형은 닿지 않을 때까지 꼬리를 든다.
    if rig.quad && m != "death" && !rig.chain[&rig::Role::Tail].is_empty() {
        let pen = |fr: &[Posed]| fr.iter().map(|p| floor - low(&skin(p))).fold(0., f32::max);
        let mut best = pen(&fr);
        for _ in 0..4 {
            if best < 0.03 * rig.h { break; }
            for f in &mut mo.frames { f[rig::TAIL].x += 0.15; }
            let t: Vec<Posed> = mo.frames.iter().map(|f| rig.apply(f)).collect();
            let p = pen(&t);
            if p >= best * 0.98 { break; }
            best = p;
            fr = t;
        }
    }
    // 칼을 빠르게 휘두를 때 손목만 튀지 않도록 앞뒤 프레임과 섞는다.
    if weapon != Weapon::None && !mo.looped {
        let w = (job.fps / 15.).round() as isize;
        for s in 0..2 {
            let i = rig.b(rig::Role::Hand, s);
            let q: Vec<_> = fr.iter().map(|p| p.l[i].r).collect();
            for k in 1..q.len().saturating_sub(1) {
                let r = w.min(k as isize).min((q.len() - 1 - k) as isize);
                let sum = (-r..=r).map(|d| { let x = q[(k as isize + d) as usize]; if x.dot(q[k]) < 0. { -x } else { x } }).fold(glam::Quat::from_xyzw(0., 0., 0., 0.), |a, b| a + b);
                fr[k].l[i].r = sum.normalize();
                rig.update(&mut fr[k]);
            }
        }
    }
    Ok(Work { name: mo.name, fr, looped: mo.looped, root_motion: mo.root_motion, source: None, warn: vec![], video: None })
}

fn imported(job: &Job, rig: &Rig, c: &ClipJob, dir: &Path) -> Res<Work> {
    let sg = load(&dir.join(&c.file), job.fps)?;
    let sr = Rig::build(&sg, &job.kind, &c.bone_map, Weapon::None).map_err(|e| format!("{}: {e}", c.file.display()))?;
    if sr.quad != rig.quad { return Err(format!("{}: 2족과 4족 사이에는 동작을 옮길 수 없습니다", c.file.display())); }
    let all = sg.clips(job.fps)?;
    let pick = match &c.clip { Some(n) => all.iter().find(|x| x.name == *n), None => all.iter().max_by_key(|x| x.frames.len()) };
    let cl = pick.ok_or(format!("{}: 동작을 찾지 못했습니다. 들어 있는 동작: {}", c.file.display(), all.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ")))?;
    let mut fr: Vec<Posed> = cl.frames.iter().map(|f| rig.retarget(&sr, f)).collect();
    let src: Vec<Posed> = cl.frames.iter().map(|f| { let mut p = sr.rest.clone(); p.l = f.clone(); sr.update(&mut p); p }).collect();
    let sv = check::check(&sr, &src, &vec![0.; src.len()], 0., c.looped, job.fps).0;
    let source = sv["foot_slide_cm_s"].as_f64().unwrap_or(0.) as f32 * rig.h / sr.h;
    let hips = rig.b(rig::Role::Hips, 2);
    let mv = fr[fr.len() - 1].p(hips) - fr[0].p(hips);
    if c.in_place && fr.len() > 1 {
        let n = (fr.len() - 1) as f32;
        for (k, p) in fr.iter_mut().enumerate() {
            let r = rig.root.unwrap();
            let off = Vec3::new(mv.x, 0., mv.z) * (k as f32 / n);
            let pm = rig.nodes[r].parent.map_or(Mat4::from_quat(rig.base), |q| p.m[q]);
            let x = pm.inverse().transform_point3(p.p(r) - off);
            p.l[r].t = x;
            rig.update(p);
        }
    }
    let name = c.name.clone().unwrap_or(cl.name.clone());
    let root_motion = !c.in_place && Vec3::new(mv.x, 0., mv.z).length() > 0.1 * rig.h;
    Ok(Work { name, fr, looped: c.looped, root_motion, source: Some(source), warn: vec![], video: None })
}

/// 참고 영상의 윤곽에 캐릭터를 맞춰 동작을 뽑는다.
fn filmed(job: &Job, rig: &Rig, v: &VideoJob, dir: &Path, extra: &mut Vec<Vec<Posed>>, (skins, prims, wp): (&[glb::Skin], &[glb::Prim], &[glb::Prim]), sheets: &Path) -> Res<Work> {
    if v.views.is_empty() { return Err(format!("{}: views에 영상을 하나 이상 적어 주세요", v.name)); }
    if extra.is_empty() { for c in &v.references { let c = ClipJob { file: c.file.clone(), clip: c.clip.clone(), name: None, looped: false, in_place: false, bone_map: c.bone_map.clone() }; extra.push(imported(job, rig, &c, dir)?.fr); } }
    let t = std::time::Instant::now();
    let mut inputs = vec![];
    let mut kinds = vec![];
    let got: Vec<Res<(Vec<video::Mask>, &str)>> = std::thread::scope(|s| {
        let hs: Vec<_> = v.views.iter().map(|w| s.spawn(move || {
            let o = video::Opts { fps: job.fps, src_fps: w.src_fps, background: w.background.clone(), threshold: w.threshold, crop: w.crop, ffmpeg: job.ffmpeg.clone(), trim: w.trim, remove_shadow: w.remove_shadow };
            video::masks(&dir.join(&w.file), &o)
        })).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (w, m) in v.views.iter().zip(got) {
        let (masks, kind) = m?;
        kinds.push(kind);
        if w.distance.is_some_and(|d| d <= 0.) || w.pitch.abs() > 80. { return Err(format!("{}: distance는 0보다 크고 pitch는 -80~80 사이여야 합니다", w.file.display())); }
        inputs.push(fit::Input { name: w.file.file_name().unwrap_or_default().to_string_lossy().into(), masks, yaw: w.yaw, pitch: w.pitch, distance: w.distance, shift: w.delay_frames });
    }
    let read = t.elapsed().as_secs_f32();
    let wp = if v.weapon_in_video { wp } else { &[] };
    let px = fit::Proxy::new(rig, skins, prims, wp, 0.02)?;
    let fine = fit::Proxy::new(rig, skins, prims, wp, 0.006)?;
    let t = std::time::Instant::now();
    let lib = fit::library(rig, job.fps, "", extra, inputs.len() > 1);
    extra.clear();
    let o = fit::fit(rig, &px, &fine, lib, &inputs, (v.max_delay * job.fps).round() as i32, job.fps, v.looped).map_err(|e| format!("{}: {e}", v.name))?;
    let mut r = o.report.clone();
    r["seconds_fitting"] = json!((t.elapsed().as_secs_f32() * 100.).round() / 100.);
    r["seconds_reading"] = json!((read * 100.).round() / 100.);
    for (c, k) in r["cameras"].as_array_mut().unwrap().iter_mut().zip(kinds) { c["background"] = json!(k); }
    let img = sheets.join(format!("{}_compare.png", safe(&v.name)));
    fit::compare(rig, &fine, &o, 8).save(&img)?;
    let (poses, root_motion) = fit::finish(&o.poses, v.in_place, v.looped);
    Ok(Work { name: v.name.clone(), fr: poses.iter().map(|p| rig.apply(p)).collect(), looped: v.looped, root_motion, source: None, warn: o.warnings, video: Some(r) })
}

fn make_demo(d: &Path) -> Res<()> {
    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    save(&d.join("human.glb"), &demo::human().to_bytes())?;
    save(&d.join("wolf.glb"), &demo::wolf().to_bytes())?;
    for (n, m, w) in [("sword", "human", "sword"), ("rifle", "human", "rifle"), ("unarmed", "human", "none"), ("wolf", "wolf", "none")] {
        let j: Value = json!({"model": format!("{m}.glb"), "out": format!("out/{n}"), "name": n, "weapon": w, "motions": ["all"]});
        save(&d.join(format!("job_{n}.json")), serde_json::to_string_pretty(&j).unwrap().as_bytes())?;
    }
    // 정답을 아는 예제 영상. 셋째 카메라는 일부러 다른 장면을 찍는다.
    let actor = eval::Actor::new(&demo::human())?;
    let fr = eval::truth(&actor, "attack");
    let mut views = vec![];
    for (n, yaw, pitch, delay, wrong) in [("front", 0., 6., 0, false), ("side", 90., 4., 2, false), ("half", 45., 8., -5, false), ("wrong", 300., 5., 0, true)] {
        let p = d.join("video").join(n);
        std::fs::create_dir_all(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut k = 0;
        let mut res = Ok(());
        eval::film(&actor, &fr, &eval::Shot { yaw, pitch, delay, wrong, off: 0. }, &mut |im| { k += 1; if res.is_ok() { res = im.save(&p.join(format!("{k:04}.png"))); } });
        res?;
        views.push(json!({"file": format!("video/{n}"), "yaw": yaw, "pitch": pitch}));
    }
    let j = json!({"model": "human.glb", "out": "out/video", "name": "video", "shadows": true, "videos": [{"name": "attack_video", "views": views}]});
    save(&d.join("job_video.json"), serde_json::to_string_pretty(&j).unwrap().as_bytes())?;
    println!("테스트 캐릭터 2개, 예제 영상 1개, 작업 파일 5개를 만들었습니다 → {}", d.display());
    Ok(())
}

fn main() {
    // 예상하지 못한 문제로 멈출 때도 이유와 위치를 알려 준다.
    std::panic::set_hook(Box::new(|i| {
        let at = i.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        eprintln!("오류: 예상하지 못한 문제로 멈췄습니다. 파일이 손상되었을 수 있습니다 ({at})");
        std::process::exit(1);
    }));
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.iter().map(|s| s.as_str()).collect::<Vec<_>>()[..] {
        ["demo", d] => make_demo(Path::new(d)),
        ["inspect", p] => inspect(Path::new(p)),
        ["run", p] => run(Path::new(p)),
        ["bench"] => eval::bench(&[]),
        ["bench", ref f @ ..] => eval::bench(f),
        _ => { println!("{HELP}"); std::process::exit(if a.is_empty() || a[0] == "--help" { 0 } else { 2 }) }
    };
    if let Err(e) = r { eprintln!("오류: {e}"); std::process::exit(1); }
}
