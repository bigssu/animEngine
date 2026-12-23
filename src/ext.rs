//! FormFrame(https://github.com/sungkue/FormFrame, AGPL-3.0-or-later) 엔진을 이 프로그램 안에서 직접 부른다.
use crate::glb::Res;
use formframe::{json::J, server::Runtime};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 끝나면 지워지는 작업 폴더
pub struct Temp(pub PathBuf);
impl Temp {
    pub fn new() -> Res<Temp> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let d = std::env::temp_dir().join(format!("motion-tool-{}-{t}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        Ok(Temp(d))
    }
}
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn call(job: Value) -> Res<Value> {
    static ENGINE: OnceLock<Result<Runtime, String>> = OnceLock::new();
    let rt = ENGINE.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(4, |n| n.get());
        // 100은 CPU 사용량을 제한하지 않는다는 뜻. 기본값 80은 Windows에서 이 프로그램 전체를 느리게 한다.
        formframe::system::init(n, false, Some(100), Some(512)).map_err(|e| e.to_string())?;
        // 어느 컴퓨터에서나 같은 그림이 나오도록 그래픽카드를 쓰지 않는다.
        formframe::system::set_default_renderer("cpu").map_err(|e| e.to_string())?;
        Ok(Runtime::new(n, 2))
    }).as_ref().map_err(|e| format!("FormFrame 엔진을 시작하지 못했습니다: {e}"))?;
    let op = job["op"].as_str().unwrap_or("").to_string();
    let j: J = formframe::parse(job.to_string().as_bytes()).map_err(|e| e.to_string())?;
    let r = rt.evaluate(&j, false).map_err(|e| format!("FormFrame {op}: {e}"))?;
    serde_json::from_str(&r.dump()).map_err(|e| format!("FormFrame {op}: {e}"))
}
/// 임시 폴더와 결과 폴더의 드라이브가 달라도 되도록 복사한다.
fn replace(a: &Path, b: &Path) -> Res<()> { std::fs::copy(a, b).map(|_| ()).map_err(|e| format!("{}: {e}", b.display())) }

/// 뼈대가 없는 모델에 뼈대를 넣는다.
pub fn rig(model: &Path, quad: bool, out: &Path) -> Res<()> {
    let t = Temp::new()?;
    let r = t.0.join("rigged.glb");
    call(json!({"op": "rig", "model": model, "skeleton": if quad { "quadruped" } else { "humanoid" }, "output": r}))?;
    replace(&r, out)
}
/// 동작 하나를 조명과 그림자가 있는 영상으로 그린다. 카메라와 조명은 엔진이 정한다.
pub fn film(model: &Path, clip: &str, size: usize, out: &Path) -> Res<()> {
    let t = Temp::new()?;
    let r = t.0.join("shot.mp4");
    call(json!({"op": "shot", "auto": true, "model": model, "clip": clip, "width": size, "height": size, "output": r}))?;
    replace(&r, out)
}
/// 재질과 그림자가 보이는 확인 이미지. 여덟 자세를 한 줄에 그린다.
pub fn sheet(model: &Path, clip: &str, fps: f32, view: &str, front: glam::Vec3, size: usize, out: &Path) -> Res<()> {
    let t = Temp::new()?;
    let r = t.0.join("sheet.png");
    call(json!({"op": "sheet", "model": model, "clip": clip, "view": view, "front": [front.x, 0, front.z], "size": size, "columns": 8, "poses": 8, "fps": fps, "quality": "balanced", "lighting": "studio", "output": r}))?;
    replace(&r, out)
}
/// 동작의 물리적인 어색함을 잰 참고 수치
pub fn score(model: &Path, clip: &str, looped: bool) -> Res<Value> {
    let r = call(json!({"op": "score", "model": model, "clip": clip}))?;
    let mut o = serde_json::Map::new();
    for (k, v) in r["metrics"].as_object().into_iter().flatten() {
        // 바닥 높이는 첫 프레임으로 짐작하므로 공중에서 시작하는 동작에서 틀린다. 바닥은 check.rs가 잰다.
        // 제자리 반복 동작의 발은 뒤로 가는 것이 맞으므로 미끄러짐도 뺀다.
        if k == "floor_penetration_cm" || looped && k == "foot_slide_cm" || !matches!(v["status"].as_str(), Some("pass" | "warn" | "fail")) { continue; }
        o.insert(k.clone(), json!({"value": v["value"], "status": v["status"], "frame": v["frame"]}));
    }
    Ok(Value::Object(o))
}
