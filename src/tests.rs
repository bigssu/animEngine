use crate::{demo, glb::*, motion, rig::*, *};

fn rig_of(g: &Glb, w: Weapon) -> Rig { Rig::build(g, "auto", &BTreeMap::new(), w).unwrap() }

#[test]
fn glb_round_trip_keeps_content() {
    let g = demo::human();
    let h = Glb::parse(&g.to_bytes()).unwrap();
    for (a, b) in g.nodes().iter().zip(h.nodes()) { assert!(a.name == b.name && a.parent == b.parent && a.rest == b.rest); }
    assert_eq!(g.prims().unwrap()[0].pos, h.prims().unwrap()[0].pos);
}
#[test]
fn broken_files_give_errors() {
    let b = demo::human().to_bytes();
    assert!(Glb::parse(b"hello").is_err());
    assert!(Glb::parse(&b[..b.len() / 2]).is_err());
}
#[test]
fn detects_body_type() {
    assert!(!rig_of(&demo::human(), Weapon::None).quad);
    assert!(rig_of(&demo::wolf(), Weapon::None).quad);
}
#[test]
fn maps_common_naming_styles() {
    for (a, b) in [("thigh_l", "mixamorig:LeftUpLeg"), ("thigh_l", "Bip01 L Thigh"), ("thigh_l", "DEF-thigh.L"), ("thigh_l", "J_Bip_L_UpperLeg"), ("thigh_l", "LeftHip")] {
        let mut g = demo::human();
        for n in g.arr("nodes") { if n["name"] == a { n["name"] = b.into(); } }
        let r = rig_of(&g, Weapon::None);
        assert_eq!(r.nodes[r.b(Role::Thigh, 0)].name, b);
    }
}
#[test]
fn missing_bone_is_named_and_can_be_mapped() {
    let mut g = demo::human();
    for n in g.arr("nodes") { if n["name"] == "calf_l" { n["name"] = "xyz".into(); } }
    assert!(Rig::build(&g, "auto", &BTreeMap::new(), Weapon::None).err().unwrap().contains("calf_l"));
    let m = BTreeMap::from([("calf_l".to_string(), "xyz".to_string())]);
    assert!(Rig::build(&g, "auto", &m, Weapon::None).is_ok());
}
#[test]
fn inserted_bones_do_not_move_the_mesh() {
    let mut g = demo::human();
    let r = rig_of(&g, Weapon::Sword);
    let before = skin_verts(&r, &g.skins().unwrap(), &g.prims().unwrap(), &r.rest);
    let raw: Vec<_> = r.rest.m.iter().map(|m| Mat4::from_quat(r.base.inverse()) * *m).collect();
    g.insert_bone("above", Some(0), Some(r.b(Role::Hips, 2)), Trs::default(), &raw).unwrap();
    let r = rig_of(&g, Weapon::Sword);
    let after = skin_verts(&r, &g.skins().unwrap(), &g.prims().unwrap(), &r.rest);
    for (a, b) in before[0].iter().zip(&after[0]) { assert!(a.distance(*b) < 1e-4); }
}
#[test]
fn walking_feet_do_not_slide() {
    for (g, w) in [(demo::human(), Weapon::None), (demo::human(), Weapon::Rifle), (demo::wolf(), Weapon::None)] {
        let r = rig_of(&g, w);
        for m in ["walk", "run"] {
            let mo = motion::make(m, r.quad, w, 60., 1., 1., r.max_stride()).unwrap();
            let fr: Vec<_> = mo.frames.iter().map(|f| r.apply(f)).collect();
            let (v, warn) = check::check(&r, &fr, &vec![0.; fr.len()], 0., true, 60.);
            assert!(warn.is_empty(), "{m} {warn:?}");
            let want = mo.speed * r.h * 100.;
            assert!((v["speed_cm_s"].as_f64().unwrap() as f32 - want).abs() < want * 0.08, "{m} {v} {want}");
        }
    }
}
#[test]
fn checker_catches_broken_motion() {
    let r = rig_of(&demo::human(), Weapon::None);
    let mo = motion::make("idle", false, Weapon::None, 30., 1., 1., 9.).unwrap();
    let mut fr: Vec<_> = mo.frames.iter().map(|f| r.apply(f)).collect();
    let n = fr.len();
    let ok = vec![0.; n];
    assert!(check::check(&r, &fr, &ok, 0., true, 30.).1.is_empty());
    assert_eq!(check::check(&r, &fr, &vec![-0.2; n], 0., true, 30.).1.len(), 1);
    // 한 프레임만 무릎을 반대로 꺾는다.
    let c = r.b(Role::Calf, 0);
    let t = r.b(Role::Thigh, 0);
    fr[9].l[t].r = r.rest.l[t].r;
    fr[9].l[c].r = r.rest.l[c].r * glam::Quat::from_rotation_x(-0.9);
    r.update(&mut fr[9]);
    let (v, w) = check::check(&r, &fr, &ok, 0., true, 30.);
    assert!(v["knee_flips"].as_i64().unwrap() > 0 && !w.is_empty(), "{v}");
}
#[test]
fn retarget_to_same_skeleton_is_identity() {
    let r = rig_of(&demo::human(), Weapon::None);
    let mo = motion::make("run", false, Weapon::None, 30., 1., 1., 9.).unwrap();
    for f in &mo.frames {
        let a = r.apply(f);
        let b = r.retarget(&r, &a.l);
        for role in [Role::Hand, Role::Foot, Role::Head] { for s in 0..3 { if let Some(i) = r.get(role, s) { assert!(a.p(i).distance(b.p(i)) < 0.015, "{role:?} {}", a.p(i).distance(b.p(i))); } } }
    }
}
#[test]
fn written_animation_reads_back() {
    let mut g = demo::human();
    let r = rig_of(&g, Weapon::None);
    let mo = motion::make("walk", false, Weapon::None, 30., 1., 1., 9.).unwrap();
    let fr: Vec<Vec<Trs>> = mo.frames.iter().map(|f| r.apply(f).l).collect();
    g.add_clip(&Clip { name: "walk".into(), fps: 30., frames: fr.clone() }, &r.joints);
    let c = &Glb::parse(&g.to_bytes()).unwrap().clips(30.).unwrap()[0];
    assert_eq!(c.frames.len(), fr.len());
    for (a, b) in c.frames.iter().zip(&fr) { for &j in &r.joints { assert!(a[j].r.dot(b[j].r).abs() > 0.9999 && a[j].t.distance(b[j].t) < 1e-4); } }
}


fn tmp(n: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("motion-tool-test-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    make_demo(&d).unwrap();
    d
}
fn job(d: &Path, j: Value) -> Res<()> { std::fs::write(d.join("j.json"), j.to_string()).unwrap(); run(&d.join("j.json")) }
fn anims(p: &Path) -> Vec<String> {
    let g = Glb::parse(&std::fs::read(p).unwrap()).unwrap();
    g.json["animations"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap().to_string()).collect()
}
#[test]
fn never_overwrites_an_input() {
    let d = tmp("over");
    let before = std::fs::read(d.join("human.glb")).unwrap();
    for j in [json!({"model":"human.glb","out":".","motions":["idle"]}), json!({"model":"human.glb","out":"x/..","motions":["idle"]}), json!({"model":"wolf.glb","out":".","name":"human","motions":["idle"],"clips":[{"file":"human.glb"}]})] {
        std::fs::create_dir_all(d.join("x")).unwrap();
        assert!(job(&d, j).unwrap_err().contains("덮어쓰게"));
    }
    assert_eq!(before, std::fs::read(d.join("human.glb")).unwrap());
    // 작업 파일 이름이 report.json인 경우
    std::fs::write(d.join("report.json"), json!({"model":"human.glb","out":".","name":"new","motions":["idle"]}).to_string()).unwrap();
    assert!(run(&d.join("report.json")).is_err());
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn name_cannot_leave_the_output_folder() {
    let d = tmp("name");
    for n in ["../../x", "a\\b", "", "..", "C:x", "nul", "com1.a", "x."] {
        assert!(job(&d, json!({"model":"human.glb","out":"o","name":n,"motions":["idle"],"sheets":false})).is_err(), "{n}");
    }
    assert!(job(&d, json!({"model":"human.glb","out":"o","name":"주인공 1","motions":["idle"],"sheets":false})).is_ok());
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn animation_names_stay_unique() {
    let d = tmp("dup");
    let mut g = demo::human();
    let r = rig_of(&g, Weapon::None);
    for n in ["Idle", "IDLE_original", "idle"] { g.add_clip(&Clip { name: n.into(), fps: 30., frames: vec![r.rest.l.clone(); 2] }, &r.joints); }
    std::fs::write(d.join("m.glb"), g.to_bytes()).unwrap();
    job(&d, json!({"model":"m.glb","out":"a","motions":["idle"],"sheets":false})).unwrap();
    job(&d, json!({"model":"a/m.glb","out":"b","motions":["idle"],"sheets":false})).unwrap();
    for (f, n) in [("a", 4), ("b", 5)] {
        let a = anims(&d.join(f).join("m.glb"));
        let u: std::collections::HashSet<String> = a.iter().map(|x| x.to_lowercase()).collect();
        assert!(a.len() == n && u.len() == n && a.last().unwrap() == "idle", "{a:?}");
    }
    job(&d, json!({"model":"m.glb","out":"c","motions":["idle"],"sheets":false,"keep_clips":false})).unwrap();
    assert_eq!(anims(&d.join("c/m.glb")), ["idle"]);
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn damaged_references_are_rejected() {
    let edit = |f: &dyn Fn(&mut Value)| { let mut g = demo::human(); f(&mut g.json); Glb::parse(&g.to_bytes()).and_then(|g| { g.prims()?; g.skins()?; Ok(()) }) };
    assert!(edit(&|_| {}).is_ok());
    assert!(edit(&|j| j["skins"][0]["joints"][3] = json!(9999)).is_err());
    assert!(edit(&|j| j["nodes"][5]["children"] = json!([1])).is_err());
    assert!(edit(&|j| { j["scenes"][0]["nodes"] = json!([]); j["nodes"][5]["children"] = json!([0]); }).is_err());
    assert!(edit(&|j| { let n = j["nodes"].as_array().unwrap().len() - 1; j["nodes"][n]["skin"] = json!(4); }).is_err());
    assert!(edit(&|j| j["accessors"][0]["count"] = json!(1u64 << 40)).is_err());
    assert!(edit(&|j| j["bufferViews"][0]["byteStride"] = json!(u64::MAX)).is_err());
}
#[test]
fn checks_agree_across_frame_rates() {
    for w in [Weapon::None, Weapon::Sword, Weapon::Rifle] {
        let r = rig_of(&demo::human(), w);
        for m in motion::ALL {
            let spin = |fps: f32| {
                let fr: Vec<_> = motion::make(m, false, w, fps, 1., 1., 9.).unwrap().frames.iter().map(|f| r.apply(f)).collect();
                check::check(&r, &fr, &vec![0.; fr.len()], 0., false, fps).0["max_spin_deg_s"].as_f64().unwrap()
            };
            let (a, b) = (spin(30.), spin(120.));
            assert!((a - b).abs() < 0.35 * a.max(300.), "{w:?} {m}: {a} {b}");
        }
    }
}
#[test]
fn one_slipping_frame_is_reported() {
    let r = rig_of(&demo::human(), Weapon::None);
    let mut fr = vec![r.rest.clone(); 60];
    let i = r.root.unwrap();
    for p in &mut fr[30..] { p.l[i].t.x += 0.02; r.update(p); }
    let (v, w) = check::check(&r, &fr, &[0.; 60], 0., false, 30.);
    assert!((v["foot_slide_cm_s"].as_f64().unwrap() - 60.).abs() < 1. && w.len() == 1, "{v}");
}

// ── 영상에서 동작 뽑기 ──
use crate::eval::{self, Actor, Shot};
fn opts() -> video::Opts { video::Opts { fps: 30., src_fps: None, background: "auto".into(), threshold: None, crop: None, ffmpeg: "ffmpeg".into(), trim: None, remove_shadow: false } }
/// 160x120 화면에 색을 칠하는 함수로 PNG 폴더를 만든다.
fn clip(name: &str, n: usize, px: &dyn Fn(usize, usize, usize) -> [u8; 4]) -> PathBuf {
    let d = std::env::temp_dir().join(format!("motion-tool-clip-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for f in 0..n {
        let mut e = png::Encoder::new(std::fs::File::create(d.join(format!("{f:03}.png"))).unwrap(), 160, 120);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let b: Vec<u8> = (0..160 * 120).flat_map(|i| px(f, i % 160, i / 160)).collect();
        e.write_header().unwrap().write_image_data(&b).unwrap();
    }
    d
}
fn body(f: usize, x: usize, y: usize) -> bool { (60..90).contains(&x) && (20..100).contains(&y) || (90..90 + 3 * f).contains(&x) && (40..50).contains(&y) }
fn overlap(m: &[video::Mask]) -> f32 {
    let (mut i, mut u) = (0, 0);
    for (f, m) in m.iter().enumerate() { for k in 0..m.w * m.h { let (v, b) = (m.on(k), body(f, k % m.w, k / m.w)); i += (v && b) as usize; u += (v || b) as usize; } }
    i as f32 / u as f32
}
#[test]
fn still_body_on_a_shaded_background_is_kept() {
    // 몸통이 거의 움직이지 않아도 배경으로 지워지면 안 된다.
    let d = clip("shade", 8, &|f, x, y| if body(f, x, y) { [90, 100, 120, 255] } else { let c = 215 - (x / 3) as u8 - (y / 8) as u8; [c, c, c, 255] });
    let (m, kind) = video::masks(&d, &opts()).unwrap();
    assert!(kind == "plain" && overlap(&m) > 0.97, "{kind} {}", overlap(&m));
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn alpha_and_mask_videos_are_recognised() {
    for (n, k) in [("alpha", 0), ("mask", 1)] {
        let d = clip(n, 6, &|f, x, y| if body(f, x, y) { [255; 4] } else if k == 0 { [10, 200, 30, 0] } else { [0, 0, 0, 255] });
        let (m, kind) = video::masks(&d, &opts()).unwrap();
        assert!(kind == n && overlap(&m) > 0.97, "{kind} {}", overlap(&m));
        std::fs::remove_dir_all(d).unwrap();
    }
}
#[test]
fn floor_shadow_is_removed_only_on_request() {
    let d = clip("floor", 6, &|f, x, y| if body(f, x, y) { [40, 60, 200, 255] } else if (90..130).contains(&x) && (92..100).contains(&y) { [120, 120, 120, 255] } else { [200, 200, 200, 255] });
    let a = overlap(&video::masks(&d, &opts()).unwrap().0);
    let b = overlap(&video::masks(&d, &video::Opts { remove_shadow: true, ..opts() }).unwrap().0);
    assert!(a < 0.92 && b > 0.97, "{a} {b}");
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn numbered_images_are_read_in_number_order() {
    let d = clip("order", 12, &|f, x, y| if body(f, x, y) { [90, 100, 120, 255] } else { [200, 200, 200, 255] });
    for f in 0..12 { std::fs::rename(d.join(format!("{f:03}.png")), d.join(format!("walk{}.png", f + 1))).unwrap(); }
    let m = video::masks(&d, &opts()).unwrap().0;
    assert!(overlap(&m) > 0.97, "{}", overlap(&m));
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn long_and_tiny_videos_are_refused() {
    let d = clip("long", 2, &|f, x, y| if body(f, x, y) { [90, 100, 120, 255] } else { [200, 200, 200, 255] });
    // 같은 이미지를 여러 번 읽게 해서 긴 영상을 흉내 낸다.
    let slow = |src: f32| video::Opts { fps: 30., src_fps: Some(src), ..opts() };
    let e = video::masks(&d, &slow(0.01)).err().unwrap();
    assert!(e.contains("60초까지") && e.contains("trim"), "{e}");
    assert_eq!(video::masks(&d, &video::Opts { trim: Some([0., 60.]), ..slow(0.01) }).unwrap().0.len(), 1801);
    for f in 0..2 {
        let mut e = png::Encoder::new(std::fs::File::create(d.join(format!("{f:03}.png"))).unwrap(), 1, 500);
        e.set_color(png::ColorType::Grayscale);
        e.write_header().unwrap().write_image_data(&[9; 500]).unwrap();
    }
    let e = video::masks(&d, &opts()).err().unwrap();
    assert!(e.contains("너무 작습니다"), "{e}");
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn missing_programs_are_explained() {
    let d = tmp("prog");
    std::fs::write(d.join("a.mp4"), b"x").unwrap();
    let e = job(&d, json!({"model":"human.glb","out":"o","ffmpeg":"no-such-program","videos":[{"name":"v","views":[{"file":"a.mp4","yaw":0}]}]})).unwrap_err();
    assert!(e.contains("ffmpeg가 필요합니다"), "{e}");
    std::fs::remove_dir_all(d).unwrap();
}
/// 메시만 남긴 모델
fn bare(mut g: Glb) -> Glb {
    let mesh: Vec<Value> = g.arr("nodes").iter().filter(|n| n["mesh"].is_number()).map(|n| json!({"mesh": n["mesh"], "name": "part"})).collect();
    g.json["scenes"] = json!([{"nodes": (0..mesh.len()).collect::<Vec<_>>()}]);
    g.json["nodes"] = json!(mesh);
    g.json.as_object_mut().unwrap().remove("skins");
    for m in g.arr("meshes") { for p in m["primitives"].as_array_mut().unwrap() { let a = p["attributes"].as_object_mut().unwrap(); a.remove("JOINTS_0"); a.remove("WEIGHTS_0"); } }
    g
}
#[test]
fn bare_models_get_a_skeleton() {
    let d = tmp("ff");
    for (n, g) in [("human", demo::human()), ("wolf", demo::wolf())] {
        std::fs::write(d.join("bare.glb"), bare(g).to_bytes()).unwrap();
        for _ in 0..2 { job(&d, json!({"model":"bare.glb","out":n,"name":"r","motions":["hit"],"sheets":false})).unwrap(); }
        assert_eq!(rig_of(&Glb::parse(&std::fs::read(d.join(n).join("r.glb")).unwrap()).unwrap(), Weapon::None).quad, n == "wolf");
    }
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn engine_draws_sheets_and_measures_physics() {
    let d = tmp("draw");
    job(&d, json!({"model":"human.glb","out":"o","weapon":"sword","motions":["walk","attack"],"physics_check":true})).unwrap();
    let r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(d.join("o/sheets/attack.png")).unwrap())).read_info().unwrap();
    assert_eq!((r.info().width, r.info().height), (2560, 640));
    let v: Value = serde_json::from_slice(&std::fs::read(d.join("o/report.json")).unwrap()).unwrap();
    // 제자리 걷기의 발 미끄러짐은 오판이므로 빠지고, 공격에는 남는다.
    assert!(v["motions"][0]["physics"]["foot_slide_cm"].is_null() && v["motions"][1]["physics"]["foot_slide_cm"]["status"] == "pass", "{v}");
    // 확인용 무기 메시는 결과 파일에 들어가지 않는다.
    assert!(!Glb::parse(&std::fs::read(d.join("o/human.glb")).unwrap()).unwrap().nodes().iter().any(|n| n.name == "weapon_preview"));
    std::fs::remove_dir_all(d).unwrap();
}
/// ffmpeg가 설치된 곳에서만 확인한다.
#[test]
fn engine_renders_a_movie() {
    if std::process::Command::new("ffmpeg").arg("-version").output().is_err() { return; }
    let d = tmp("movie");
    job(&d, json!({"model":"human.glb","out":"o","motions":["hit"],"sheets":false,"render":true,"render_size":128})).unwrap();
    assert!(std::fs::metadata(d.join("o/renders/hit.mp4")).unwrap().len() > 1000);
    std::fs::remove_dir_all(d).unwrap();
}

const CAMS: [Shot; 3] = [Shot { yaw: 0., pitch: 6., delay: 0, wrong: false, off: 0. }, Shot { yaw: 90., pitch: 4., delay: 2, wrong: false, off: 0. }, Shot { yaw: 45., pitch: 8., delay: -5, wrong: false, off: 0. }];
#[test]
fn video_capture_finds_the_pose_and_the_time_offsets() {
    let a = Actor::new(&demo::human()).unwrap();
    let s = eval::case(&a, &eval::truth(&a, "hit"), &a, &CAMS, "hit").unwrap();
    assert!(s.deg < 3. && s.end > 93. && s.delays == [0, 2, -5] && s.used == [true; 3], "{} {} {:?}", s.deg, s.end, s.delays);
}
#[test]
fn four_legged_capture_works() {
    let a = Actor::new(&demo::wolf()).unwrap();
    let s = eval::case(&a, &eval::truth(&a, "hit"), &a, &CAMS, "hit").unwrap();
    assert!(s.deg < 6. && s.end > 90. && s.delays == [0, 2, -5], "{} {} {:?}", s.deg, s.end, s.delays);
}
#[test]
fn a_camera_showing_something_else_is_left_out() {
    let a = Actor::new(&demo::human()).unwrap();
    let mut c = CAMS;
    c[1].wrong = true;
    let s = eval::case(&a, &eval::truth(&a, "hit"), &a, &c, "hit").unwrap();
    assert!(s.used == [true, false, true] && s.deg < 5., "{:?} {}", s.used, s.deg);
}
#[test]
fn captured_run_stays_on_the_floor() {
    let a = Actor::new(&demo::human()).unwrap();
    let fr = eval::truth(&a, "run");
    let inputs = eval::inputs(&a, &fr, &CAMS);
    let o = fit::fit(&a.rig, &a.px, &a.fine, fit::library(&a.rig, 30., "run", &[], true), &inputs, 15, 30., false).unwrap();
    let hips = a.rig.b(Role::Hips, 2);
    let n = fr.len() as f32;
    let up = o.poses.iter().zip(&fr).map(|(p, q)| a.rig.apply(p).p(hips).y - q.p(hips).y).sum::<f32>() / n;
    assert!(up.abs() < 0.02, "{up}");
}
#[test]
fn one_camera_gives_a_warning() {
    let a = Actor::new(&demo::human()).unwrap();
    let inputs = eval::inputs(&a, &eval::truth(&a, "hit"), &CAMS[..1]);
    let o = fit::fit(&a.rig, &a.px, &a.fine, fit::library(&a.rig, 30., "", &[], false), &inputs, 15, 30., false).unwrap();
    assert!(o.warnings.iter().any(|w| w.contains("카메라가 하나뿐")), "{:?}", o.warnings);
}
#[test]
fn poses_can_be_read_back_from_bones() {
    for g in [demo::human(), demo::wolf()] {
        let r = rig_of(&g, Weapon::None);
        for m in ["run", "attack", "hit"] { for f in motion::make(m, r.quad, Weapon::None, 10., 1., 1., r.max_stride()).unwrap().frames {
            let a = r.apply(&f);
            let b = r.apply(&r.extract(&a));
            for role in [Role::Hand, Role::Foot, Role::Head, Role::Calf] { for s in 0..3 { if let Some(i) = r.get(role, s) { assert!(a.p(i).distance(b.p(i)) < 0.03, "{m} {role:?} {}", a.p(i).distance(b.p(i))); } } }
        } }
    }
}

// ── 편집 ──
fn edited(r: &Rig, fr: &[Posed], e: Value) -> Vec<Posed> { edit::apply(r, fr.to_vec(), &serde_json::from_value(e).unwrap(), 30., false).unwrap() }
fn swing(r: &Rig) -> Vec<Posed> { motion::make("attack", false, Weapon::None, 30., 1., 1., 9.).unwrap().frames.iter().map(|f| r.apply(f)).collect() }
#[test]
fn trim_and_speed_change_the_length() {
    let r = rig_of(&demo::human(), Weapon::None);
    let fr = swing(&r);
    assert_eq!(edited(&r, &fr, json!({"trim": [0.1, 0.5]})).len(), 13);
    let d = edited(&r, &fr, json!({"speed": 2.0})).len() as i32 - (fr.len() as i32 - 1) / 2 - 1;
    assert!(d.abs() <= 1, "{d}");
}
#[test]
fn mirroring_twice_gives_the_original() {
    let r = rig_of(&demo::human(), Weapon::None);
    let fr = swing(&r);
    let one = edited(&r, &fr, json!({"mirror": true}));
    let two = edited(&r, &one, json!({"mirror": true}));
    let (h, l) = (r.b(Role::Hand, 0), r.b(Role::Hand, 1));
    for ((a, b), c) in fr.iter().zip(&one).zip(&two) {
        assert!(a.p(h).distance(c.p(h)) < 0.01);
        let m = b.p(l);
        assert!(a.p(h).distance(Vec3::new(-m.x, m.y, m.z)) < 0.02);
    }
}
#[test]
fn rotating_one_bone_leaves_the_rest_alone() {
    let r = rig_of(&demo::human(), Weapon::None);
    let fr = swing(&r);
    let e = edited(&r, &fr, json!({"rotate": [{"bone": "upperarm_l", "deg": [0, 0, 30], "from": 0.3, "to": 0.5, "blend": 0.05}]}));
    let (a, b) = (r.b(Role::Hand, 0), r.b(Role::Hand, 1));
    let u = r.b(Role::UpArm, 0);
    let deg = fr[12].r[u].angle_between(e[12].r[u]).to_degrees();
    assert!((deg - 30.).abs() < 0.5, "{deg}");
    assert!(fr[0].p(a).distance(e[0].p(a)) < 1e-3 && fr.iter().zip(&e).all(|(x, y)| x.p(b).distance(y.p(b)) < 1e-3));
}
#[test]
fn mistakes_in_a_job_are_reported() {
    let d = tmp("bad");
    for (j, w) in [
        (json!({"model":"human.glb","out":"o","motions":["idle"],"edits":{"nope":{"speed":2.0}}}), "nope"),
        (json!({"model":"human.glb","out":"o","motions":["idle"],"edits":{"idle":{"rotate":[{"bone":"tentacle","deg":[1,0,0]}]}}}), "tentacle"),
        (json!({"model":"human.glb","out":"o","videos":[{"name":"v","views":[]}]}), "views"),
        // 영상을 읽기 전에 편집 실수부터 알려준다.
        (json!({"model":"human.glb","out":"o","videos":[{"name":"v","views":[{"file":"none.mp4","yaw":0}]}],"edits":{"vv":{"speed":2}}}), "vv"),
        (json!({"model":"human.glb","out":"o","videos":[{"name":"v","views":[{"file":"none.mp4","yaw":0}]}],"edits":{"v":{"move":[{"bone":"head","cm":[1,0,0]}]}}}), "move는"),
        (json!({"model":"human.glb","out":"o","render_size":9,"motions":["idle"]}), "render_size"),
    ] { let e = job(&d, j).unwrap_err(); assert!(e.contains(w), "{e}"); }
    // 확인용 이미지 폴더를 입력 영상으로 쓰면 결과와 섞이므로 거절한다.
    std::fs::create_dir_all(d.join("o/sheets")).unwrap();
    assert!(job(&d, json!({"model":"human.glb","out":"o","videos":[{"name":"v","views":[{"file":"o/sheets","yaw":0}]}]})).unwrap_err().contains("덮어쓰게"));
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn shadow_images_are_written_and_transparent() {
    let d = tmp("shadow");
    job(&d, json!({"model":"human.glb","out":"o","motions":["idle"],"sheets":false,"shadows":true})).unwrap();
    let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(d.join("o/sheets/idle_shadow.png")).unwrap())).read_info().unwrap();
    let mut b = vec![0; r.output_buffer_size().unwrap()];
    assert_eq!(r.next_frame(&mut b).unwrap().color_type, png::ColorType::Rgba);
    let on = b.chunks(4).filter(|p| p[3] > 0).count();
    assert!(on > 500 && on < b.len() / 8, "{on}");
    assert!(!d.join("o/sheets/idle.png").exists());
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn transferred_rifle_clips_keep_the_left_hand_on_the_gun() {
    let d = tmp("grip");
    job(&d, json!({"model":"human.glb","out":"a","weapon":"rifle","motions":["run"],"sheets":false,"edits":{"run":{"move":[{"bone":"hand_l","cm":[12,-10,-8]}]}}})).unwrap();
    job(&d, json!({"model":"human.glb","out":"b","weapon":"rifle","sheets":false,"clips":[{"file":"a/human.glb","name":"r2"}]})).unwrap();
    let g = Glb::parse(&std::fs::read(d.join("b/human.glb")).unwrap()).unwrap();
    let r = rig_of(&g, Weapon::Rifle);
    let w = r.nodes.iter().position(|n| n.name == "weapon_r").unwrap();
    let c = g.clips(30.).unwrap();
    let src = Glb::parse(&std::fs::read(d.join("a/human.glb")).unwrap()).unwrap();
    let rs = rig_of(&src, Weapon::Rifle);
    let ws = rs.nodes.iter().position(|n| n.name == "weapon_r").unwrap();
    // 가져올 동작은 왼손이 총에서 떨어져 있다.
    let mut p = rs.rest.clone(); p.l = src.clips(30.).unwrap().remove(0).frames.remove(5); rs.update(&mut p);
    let off = p.p(rs.b(Role::Hand, 0)).distance(p.p(ws));
    let gap: Vec<f32> = c.iter().find(|c| c.name == "r2").unwrap().frames.iter().map(|f| { let mut p = r.rest.clone(); p.l = f.clone(); r.update(&mut p); p.p(r.b(Role::Hand, 0)).distance(p.p(w)) }).collect();
    let (lo, hi) = gap.iter().fold((f32::MAX, 0f32), |a, x| (a.0.min(*x), a.1.max(*x)));
    assert!(hi - lo < 0.03 && (off - lo).abs() > 0.03, "{lo} {hi} {off}");
    std::fs::remove_dir_all(d).unwrap();
}
