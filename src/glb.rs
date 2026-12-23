//! GLB 읽기/쓰기. 원본 JSON과 바이너리를 보존한 채 뼈와 애니메이션만 덧붙인다.
use glam::{Mat4, Quat, Vec3};
use serde_json::{json, Value};

pub type Res<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trs {
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
}
impl Default for Trs {
    fn default() -> Self {
        Trs { t: Vec3::ZERO, r: Quat::IDENTITY, s: Vec3::ONE }
    }
}
impl Trs {
    pub fn mat(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.s, self.r, self.t)
    }
    pub fn from_mat(m: &Mat4) -> Self {
        let (s, r, t) = m.to_scale_rotation_translation();
        Trs { t, r: r.normalize(), s }
    }
}

/// 노드별 트랙. 비어 있으면 기본 자세를 유지한다.
#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub name: String,
    pub fps: f32,
    pub frames: Vec<Vec<Trs>>, // [frame][node]
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Trs,
}

pub struct Prim {
    pub node: usize,
    pub skin: Option<usize>,
    pub pos: Vec<Vec3>,
    pub idx: Vec<u32>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub color: [f32; 3],
}

pub struct Skin {
    pub joints: Vec<usize>,
    pub ibm: Vec<Mat4>,
}

pub struct Glb {
    pub json: Value,
    pub bin: Vec<u8>,
}

fn us(v: &Value) -> Option<usize> {
    v.as_u64().map(|x| x as usize)
}
fn floats(v: &Value) -> Vec<f32> {
    v.as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.) as f32).collect()).unwrap_or_default()
}

impl Glb {
    pub fn new() -> Self {
        Glb {
            json: json!({"asset":{"version":"2.0","generator":"motion-tool"},"scene":0,"scenes":[{"nodes":[]}],
                "nodes":[],"buffers":[{"byteLength":0}],"bufferViews":[],"accessors":[]}),
            bin: vec![],
        }
    }

    pub fn parse(data: &[u8]) -> Res<Self> {
        if data.len() < 20 || &data[..4] != b"glTF" {
            return Err("GLB 파일이 아닙니다".into());
        }
        let u32at = |o: usize| u32::from_le_bytes(data[o..o + 4].try_into().unwrap()) as usize;
        if u32at(4) != 2 {
            return Err("glTF 2.0만 지원합니다".into());
        }
        let (mut o, mut js, mut bin) = (12, None, vec![]);
        while o + 8 <= data.len() {
            let (n, k) = (u32at(o), u32at(o + 4));
            let body = data.get(o + 8..o + 8 + n).ok_or("GLB 파일이 중간에 잘렸습니다")?;
            match k {
                0x4E4F534A => js = Some(serde_json::from_slice::<Value>(body).map_err(|e| format!("GLB JSON 오류: {e}"))?),
                0x004E4942 => bin = body.to_vec(),
                _ => {}
            }
            o += 8 + n;
        }
        let json = js.ok_or("GLB 안에 JSON이 없습니다")?;
        for e in json["extensionsRequired"].as_array().into_iter().flatten() {
            let e = e.as_str().unwrap_or("");
            if e.contains("draco") || e.contains("meshopt") || e.contains("quantization") {
                return Err(format!("압축된 GLB는 지원하지 않습니다({e}). 압축을 끄고 다시 내보내 주세요"));
            }
        }
        if json["buffers"].as_array().map_or(0, |b| b.len()) > 1 || json["buffers"][0]["uri"].is_string() {
            return Err("외부 버퍼를 쓰는 파일은 지원하지 않습니다. 단일 GLB로 내보내 주세요".into());
        }
        let g = Glb { json, bin };
        g.validate()?;
        Ok(g)
    }

    /// 손상된 파일의 잘못된 참조를 미리 걸러 이후 계산이 안전하도록 한다.
    fn validate(&self) -> Res<()> {
        let len = |k: &str| self.json[k].as_array().map_or(0, |a| a.len());
        let (nn, nm, ns) = (len("nodes"), len("meshes"), len("skins"));
        let bad = |s: String| Err(format!("손상된 GLB입니다: {s}"));
        let mut parent = vec![None; nn];
        for (i, n) in self.json["nodes"].as_array().into_iter().flatten().enumerate() {
            for c in n["children"].as_array().into_iter().flatten() {
                let Some(c) = us(c).filter(|c| *c < nn) else { return bad(format!("노드 {i}의 자식 번호가 잘못되었습니다")) };
                if parent[c].is_some() { return bad(format!("노드 {c}의 부모가 둘 이상입니다")); }
                parent[c] = Some(i);
            }
            for (k, m) in [("mesh", nm), ("skin", ns)] {
                if !n[k].is_null() && us(&n[k]).is_none_or(|x| x >= m) { return bad(format!("노드 {i}의 {k} 번호가 잘못되었습니다")); }
            }
            if n["matrix"].is_array() && floats(&n["matrix"]).len() != 16 { return bad(format!("노드 {i}의 행렬 크기가 잘못되었습니다")); }
        }
        // 부모를 따라 올라갔을 때 노드 수를 넘으면 순환이다.
        let mut depth = vec![0usize; nn];
        for i in 0..nn {
            let (mut path, mut at) = (vec![], Some(i));
            while let Some(k) = at {
                if depth[k] > 0 { break; }
                if path.len() > nn { return bad("노드가 서로를 부모로 가리킵니다".into()); }
                path.push(k);
                at = parent[k];
            }
            for k in path { depth[k] = 1; }
        }
        for (i, s) in self.json["skins"].as_array().into_iter().flatten().enumerate() {
            if s["joints"].as_array().into_iter().flatten().any(|j| us(j).is_none_or(|j| j >= nn)) { return bad(format!("스킨 {i}의 뼈 번호가 잘못되었습니다")); }
        }
        Ok(())
    }

    pub fn to_bytes(&self) -> Vec<u8> { let mut o = vec![]; self.put(&mut o).unwrap(); o }
    /// 메모리에 복사본을 만들지 않고 바로 파일로 쓴다.
    pub fn write(&self, p: &std::path::Path) -> Res<()> {
        let e = |e: std::io::Error| format!("{}: {e}", p.display());
        let mut f = std::io::BufWriter::new(std::fs::File::create(p).map_err(e)?);
        self.put(&mut f).and_then(|_| std::io::Write::flush(&mut f)).map_err(e)
    }
    fn put(&self, o: &mut dyn std::io::Write) -> std::io::Result<()> {
        let pad = self.bin.len().next_multiple_of(4);
        let mut top = serde_json::Map::new();
        for (k, v) in self.json.as_object().unwrap() { if k != "accessors" && k != "bufferViews" { top.insert(k.clone(), v.clone()); } }
        top.insert("buffers".into(), json!([{"byteLength": pad}]));
        let mut s = serde_json::to_vec(&top).unwrap();
        for k in ["accessors", "bufferViews"] {
            if self.json[k].is_null() { continue; }
            s.pop();
            s.extend(format!(",\"{k}\":").bytes());
            serde_json::to_writer(&mut s, &self.json[k]).unwrap();
            s.push(b'}');
        }
        s.resize(s.len().next_multiple_of(4), b' ');
        o.write_all(b"glTF")?;
        for v in [2, (12 + 8 + s.len() + 8 + pad) as u32, s.len() as u32, 0x4E4F534A] { o.write_all(&v.to_le_bytes())?; }
        o.write_all(&s)?;
        o.write_all(&(pad as u32).to_le_bytes())?;
        o.write_all(&0x004E4942u32.to_le_bytes())?;
        o.write_all(&self.bin)?;
        o.write_all(&[0; 3][..pad - self.bin.len()])
    }

    pub fn arr(&mut self, k: &str) -> &mut Vec<Value> {
        if !self.json[k].is_array() {
            self.json[k] = json!([]);
        }
        self.json[k].as_array_mut().unwrap()
    }
    fn push(&mut self, k: &str, v: Value) -> usize {
        let a = self.arr(k);
        a.push(v);
        a.len() - 1
    }

    pub fn read_acc(&self, i: usize) -> Res<(Vec<f32>, usize)> {
        let a = &self.json["accessors"][i];
        if !a["sparse"].is_null() {
            return Err("sparse accessor는 지원하지 않습니다".into());
        }
        let n = match a["type"].as_str().unwrap_or("") {
            "SCALAR" => 1, "VEC2" => 2, "VEC3" => 3, "VEC4" => 4, "MAT4" => 16,
            t => return Err(format!("알 수 없는 accessor 형식 {t}")),
        };
        let ct = a["componentType"].as_u64().unwrap_or(0);
        let sz = match ct { 5120 | 5121 => 1, 5122 | 5123 => 2, 5125 | 5126 => 4, _ => return Err("알 수 없는 componentType".into()) };
        let norm = a["normalized"].as_bool().unwrap_or(false);
        let count = us(&a["count"]).unwrap_or(0);
        if count > 100_000_000 { return Err("손상된 GLB입니다: accessor 개수가 비정상적으로 큽니다".into()); }
        let Some(bv) = us(&a["bufferView"]) else { return Ok((vec![0.; count * n], n)) };
        let bv = &self.json["bufferViews"][bv];
        let base = us(&bv["byteOffset"]).unwrap_or(0).saturating_add(us(&a["byteOffset"]).unwrap_or(0));
        let stride = us(&bv["byteStride"]).unwrap_or(n * sz);
        let end = count.saturating_sub(1).checked_mul(stride).and_then(|x| x.checked_add(base)).and_then(|x| x.checked_add(n * sz));
        if count > 0 && end.is_none_or(|e| e > self.bin.len()) {
            return Err("GLB accessor가 버퍼 범위를 벗어났습니다".into());
        }
        let mut out = Vec::with_capacity(count * n);
        for k in 0..count {
            for c in 0..n {
                let p = base + k * stride + c * sz;
                let b = &self.bin[p..p + sz];
                out.push(match ct {
                    5120 => { let v = b[0] as i8 as f32; if norm { (v / 127.).max(-1.) } else { v } }
                    5121 => { let v = b[0] as f32; if norm { v / 255. } else { v } }
                    5122 => { let v = i16::from_le_bytes([b[0], b[1]]) as f32; if norm { (v / 32767.).max(-1.) } else { v } }
                    5123 => { let v = u16::from_le_bytes([b[0], b[1]]) as f32; if norm { v / 65535. } else { v } }
                    5125 => u32::from_le_bytes(b.try_into().unwrap()) as f32,
                    _ => f32::from_le_bytes(b.try_into().unwrap()),
                });
            }
        }
        Ok((out, n))
    }

    pub fn push_view(&mut self, bytes: &[u8]) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let off = self.bin.len();
        self.bin.extend(bytes);
        self.push("bufferViews", json!({"buffer":0,"byteOffset":off,"byteLength":bytes.len()}))
    }
    pub fn push_f32(&mut self, d: &[f32], ty: &str, minmax: bool) -> usize {
        let n = match ty { "SCALAR" => 1, "VEC2" => 2, "VEC3" => 3, "VEC4" => 4, _ => 16 };
        let b: Vec<u8> = d.iter().flat_map(|x| x.to_le_bytes()).collect();
        let v = self.push_view(&b);
        let mut a = json!({"bufferView":v,"componentType":5126,"count":d.len()/n,"type":ty});
        if minmax {
            let f = |init: f32, op: fn(f32, f32) -> f32| -> Vec<f32> { (0..n).map(|c| d.iter().skip(c).step_by(n).fold(init, |x, y| op(x, *y))).collect() };
            a["min"] = json!(f(f32::INFINITY, f32::min));
            a["max"] = json!(f(f32::NEG_INFINITY, f32::max));
        }
        self.push("accessors", a)
    }
    pub fn push_u32(&mut self, d: &[u32]) -> usize {
        let b: Vec<u8> = d.iter().flat_map(|x| x.to_le_bytes()).collect();
        let v = self.push_view(&b);
        self.push("accessors", json!({"bufferView":v,"componentType":5125,"count":d.len(),"type":"SCALAR"}))
    }
    pub fn push_joints(&mut self, d: &[[u16; 4]]) -> usize {
        let b: Vec<u8> = d.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
        let v = self.push_view(&b);
        self.push("accessors", json!({"bufferView":v,"componentType":5123,"count":d.len(),"type":"VEC4"}))
    }

    pub fn add_material(&mut self, name: &str, c: [f32; 4]) -> usize {
        self.push("materials", json!({"name":name,"pbrMetallicRoughness":{"baseColorFactor":c,"metallicFactor":0.0,"roughnessFactor":0.8}}))
    }
    pub fn add_mesh(&mut self, name: &str, prims: Vec<Value>) -> usize {
        self.push("meshes", json!({"name":name,"primitives":prims}))
    }
    /// 노드를 추가한다. parent가 없으면 장면 최상위에 둔다.
    pub fn add_node(&mut self, name: &str, parent: Option<usize>, x: Trs) -> usize {
        let i = self.push("nodes", json!({"name":name,"translation":x.t.to_array(),"rotation":x.r.to_array(),"scale":x.s.to_array()}));
        match parent {
            Some(p) => {
                let n = &mut self.json["nodes"][p];
                if !n["children"].is_array() { n["children"] = json!([]); }
                n["children"].as_array_mut().unwrap().push(json!(i));
            }
            None => {
                let s = self.scene();
                let sc = &mut self.json["scenes"][s];
                if !sc["nodes"].is_array() { sc["nodes"] = json!([]); }
                sc["nodes"].as_array_mut().unwrap().push(json!(i));
            }
        }
        i
    }
    fn scene(&self) -> usize { us(&self.json["scene"]).unwrap_or(0) }

    pub fn add_skin(&mut self, joints: &[usize], ibm: &[Mat4]) -> usize {
        let d: Vec<f32> = ibm.iter().flat_map(|m| m.to_cols_array()).collect();
        let a = self.push_f32(&d, "MAT4", false);
        self.push("skins", json!({"joints":joints,"inverseBindMatrices":a}))
    }

    pub fn nodes(&self) -> Vec<Node> {
        let e = vec![];
        let ns = self.json["nodes"].as_array().unwrap_or(&e);
        let mut out: Vec<Node> = ns.iter().enumerate().map(|(i, n)| {
            let rest = if n["matrix"].is_array() {
                Trs::from_mat(&Mat4::from_cols_slice(&floats(&n["matrix"])))
            } else {
                let (t, r, s) = (floats(&n["translation"]), floats(&n["rotation"]), floats(&n["scale"]));
                Trs {
                    t: if t.len() == 3 { Vec3::from_slice(&t) } else { Vec3::ZERO },
                    r: if r.len() == 4 { Quat::from_slice(&r).normalize() } else { Quat::IDENTITY },
                    s: if s.len() == 3 { Vec3::from_slice(&s) } else { Vec3::ONE },
                }
            };
            Node { name: n["name"].as_str().map(String::from).unwrap_or(format!("node_{i}")), parent: None, rest }
        }).collect();
        for (i, n) in ns.iter().enumerate() {
            for c in n["children"].as_array().into_iter().flatten().filter_map(us) {
                if c < out.len() { out[c].parent = Some(i); }
            }
        }
        out
    }

    pub fn skins(&self) -> Res<Vec<Skin>> {
        self.json["skins"].as_array().into_iter().flatten().map(|s| {
            let joints: Vec<usize> = s["joints"].as_array().into_iter().flatten().filter_map(us).collect();
            let ibm = match us(&s["inverseBindMatrices"]) {
                Some(a) => self.read_acc(a)?.0.chunks_exact(16).map(Mat4::from_cols_slice).collect(),
                None => vec![Mat4::IDENTITY; joints.len()],
            };
            if ibm.len() < joints.len() { return Err("스킨의 바인드 행렬 개수가 부족합니다".into()); }
            Ok(Skin { joints, ibm })
        }).collect()
    }

    pub fn prims(&self) -> Res<Vec<Prim>> {
        let mut out = vec![];
        for (ni, n) in self.json["nodes"].as_array().into_iter().flatten().enumerate() {
            let Some(m) = us(&n["mesh"]) else { continue };
            for p in self.json["meshes"][m]["primitives"].as_array().into_iter().flatten() {
                if p["mode"].as_u64().unwrap_or(4) != 4 { continue; }
                let at = &p["attributes"];
                let Some(pa) = us(&at["POSITION"]) else { continue };
                let v3 = |a: usize| -> Res<Vec<Vec3>> { Ok(self.read_acc(a)?.0.chunks_exact(3).map(Vec3::from_slice).collect()) };
                let pos = v3(pa)?;
                if pos.iter().any(|p| !p.is_finite()) { return Err("손상된 GLB입니다: 정점 위치에 잘못된 숫자가 있습니다".into()); }
                let idx: Vec<u32> = match us(&p["indices"]) {
                    // f32로는 2^24 이상의 정점 번호를 정확히 표현할 수 없다.
                    Some(_) if pos.len() >= 1 << 24 => return Err("정점이 너무 많은 메시입니다".into()),
                    Some(a) => self.read_acc(a)?.0.iter().map(|x| *x as u32).collect(),
                    None => (0..pos.len() as u32).collect(),
                };
                if idx.iter().any(|i| *i as usize >= pos.len()) { return Err("메시의 정점 번호가 잘못되었습니다".into()); }
                let (mut joints, mut weights) = (vec![], vec![]);
                if let (Some(j), Some(w)) = (us(&at["JOINTS_0"]), us(&at["WEIGHTS_0"])) {
                    joints = self.read_acc(j)?.0.chunks_exact(4).map(|c| [c[0] as u16, c[1] as u16, c[2] as u16, c[3] as u16]).collect();
                    weights = self.read_acc(w)?.0.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
                }
                let mut color = [0.75, 0.72, 0.66];
                if let Some(mi) = us(&p["material"]) {
                    let m = &self.json["materials"][mi]["pbrMetallicRoughness"];
                    let c = floats(&m["baseColorFactor"]);
                    if c.len() >= 3 && m["baseColorTexture"].is_null() { color = [c[0], c[1], c[2]]; }
                }
                let skin = if joints.len() == pos.len() && weights.len() == pos.len() { us(&n["skin"]) } else { None };
                out.push(Prim { node: ni, skin, pos, idx, joints, weights, color });
            }
        }
        Ok(out)
    }

    /// 파일에 든 애니메이션을 일정한 간격으로 샘플링한다.
    pub fn clips(&self, fps: f32) -> Res<Vec<Clip>> {
        let nodes = self.nodes();
        let mut out = vec![];
        for (ai, a) in self.json["animations"].as_array().into_iter().flatten().enumerate() {
            struct Tr { node: usize, path: u8, t: Vec<f32>, v: Vec<f32>, n: usize, interp: u8 }
            let mut trs = vec![];
            for c in a["channels"].as_array().into_iter().flatten() {
                let Some(node) = us(&c["target"]["node"]) else { continue };
                let path = match c["target"]["path"].as_str() { Some("translation") => 0, Some("rotation") => 1, Some("scale") => 2, _ => continue };
                let s = &a["samplers"][us(&c["sampler"]).unwrap_or(0)];
                let t = self.read_acc(us(&s["input"]).ok_or("애니메이션 입력이 없습니다")?)?.0;
                let (v, n) = self.read_acc(us(&s["output"]).ok_or("애니메이션 출력이 없습니다")?)?;
                let interp = match s["interpolation"].as_str() { Some("STEP") => 1, Some("CUBICSPLINE") => 2, _ => 0 };
                if t.is_empty() || node >= nodes.len() || v.len() < t.len() * n * if interp == 2 { 3 } else { 1 } { continue; }
                trs.push(Tr { node, path, t, v, n, interp });
            }
            if trs.is_empty() { continue; }
            let t0 = trs.iter().map(|x| x.t[0]).fold(f32::INFINITY, f32::min);
            let t1 = trs.iter().map(|x| *x.t.last().unwrap()).fold(0., f32::max);
            let count = ((t1 - t0) * fps).round() as usize + 1;
            let mut frames = vec![nodes.iter().map(|n| n.rest).collect::<Vec<_>>(); count];
            for x in &trs {
                for (f, fr) in frames.iter_mut().enumerate() {
                    let t = t0 + f as f32 / fps;
                    let k = x.t.partition_point(|y| *y <= t).saturating_sub(1);
                    let k1 = (k + 1).min(x.t.len() - 1);
                    let d = x.t[k1] - x.t[k];
                    let u = if d > 0. && x.interp != 1 { ((t - x.t[k]) / d).clamp(0., 1.) } else { 0. };
                    let get = |k: usize, part: usize| -> &[f32] {
                        let o = if x.interp == 2 { (k * 3 + part) * x.n } else { k * x.n };
                        &x.v[o..o + x.n]
                    };
                    let (a, b) = (get(k, 1), get(k1, 1));
                    let mut v = [0f32; 4];
                    if x.interp == 2 {
                        let (ma, mb) = (get(k, 2), get(k1, 0));
                        let (u2, u3) = (u * u, u * u * u);
                        for c in 0..x.n.min(4) {
                            v[c] = (2. * u3 - 3. * u2 + 1.) * a[c] + (u3 - 2. * u2 + u) * d * ma[c] + (3. * u2 - 2. * u3) * b[c] + (u3 - u2) * d * mb[c];
                        }
                    } else if x.path == 1 {
                        v = Quat::from_slice(a).normalize().slerp(Quat::from_slice(b).normalize(), u).to_array();
                    } else {
                        for c in 0..x.n.min(4) { v[c] = a[c] + (b[c] - a[c]) * u; }
                    }
                    let o = &mut fr[x.node];
                    match x.path {
                        0 => o.t = Vec3::new(v[0], v[1], v[2]),
                        1 => o.r = Quat::from_array(v).normalize(),
                        _ => o.s = Vec3::new(v[0], v[1], v[2]),
                    }
                }
            }
            out.push(Clip { name: a["name"].as_str().map(String::from).unwrap_or(format!("clip_{ai}")), fps, frames });
        }
        Ok(out)
    }

    /// 지정한 노드들의 회전은 항상, 이동과 크기는 기본값과 다를 때만 기록한다.
    pub fn add_clip(&mut self, c: &Clip, which: &[usize]) {
        let rest = self.nodes();
        let times: Vec<f32> = (0..c.frames.len()).map(|i| i as f32 / c.fps).collect();
        let ti = self.push_f32(&times, "SCALAR", true);
        let (mut ch, mut sm) = (vec![], vec![]);
        for &n in which {
            let mut add = |g: &mut Glb, d: Vec<f32>, ty: &str, path: &str| {
                let o = g.push_f32(&d, ty, false);
                sm.push(json!({"input":ti,"output":o,"interpolation":"LINEAR"}));
                ch.push(json!({"sampler":sm.len()-1,"target":{"node":n,"path":path}}));
            };
            let mut prev = Quat::IDENTITY;
            let r: Vec<f32> = c.frames.iter().flat_map(|f| {
                let mut q = f[n].r;
                if q.dot(prev) < 0. { q = -q; }
                prev = q;
                q.to_array()
            }).collect();
            add(self, r, "VEC4", "rotation");
            if c.frames.iter().any(|f| !f[n].t.abs_diff_eq(rest[n].rest.t, 1e-6)) {
                add(self, c.frames.iter().flat_map(|f| f[n].t.to_array()).collect(), "VEC3", "translation");
            }
            if c.frames.iter().any(|f| !f[n].s.abs_diff_eq(rest[n].rest.s, 1e-4)) {
                add(self, c.frames.iter().flat_map(|f| f[n].s.to_array()).collect(), "VEC3", "scale");
            }
        }
        self.push("animations", json!({"name":c.name,"channels":ch,"samplers":sm}));
    }

    /// 새 뼈를 모든 관련 스킨에 등록한다. below가 있으면 그 노드의 부모 자리에 끼워 넣는다.
    pub fn insert_bone(&mut self, name: &str, parent: Option<usize>, below: Option<usize>, local: Trs, globals: &[Mat4]) -> Res<usize> {
        let old = self.nodes();
        let skins = self.skins()?;
        let i = self.add_node(name, parent, local);
        if let Some(b) = below {
            let keep = |v: &mut Value| { if let Some(a) = v.as_array_mut() { a.retain(|x| us(x) != Some(b)); } };
            match old[b].parent {
                Some(p) => keep(&mut self.json["nodes"][p]["children"]),
                None => { let s = self.scene(); keep(&mut self.json["scenes"][s]["nodes"]) }
            }
            self.json["nodes"][i]["children"] = json!([b]);
        }
        let g = parent.map_or(Mat4::IDENTITY, |p| globals[p]) * local.mat();
        for (si, s) in skins.iter().enumerate() {
            let anchor = below.or(parent);
            let Some(k) = s.joints.iter().position(|j| Some(*j) == anchor) else { continue };
            // 기준 뼈와 같은 메시 공간을 쓰도록 바인드 행렬을 유도한다.
            let w = globals[s.joints[k]] * s.ibm[k];
            let mut ibm = s.ibm.clone();
            ibm.truncate(s.joints.len());
            ibm.push(g.inverse() * w);
            let d: Vec<f32> = ibm.iter().flat_map(|m| m.to_cols_array()).collect();
            let a = self.push_f32(&d, "MAT4", false);
            let sk = &mut self.json["skins"][si];
            sk["inverseBindMatrices"] = json!(a);
            sk["joints"].as_array_mut().unwrap().push(json!(i));
            sk.as_object_mut().unwrap().remove("skeleton");
        }
        Ok(i)
    }
}

pub fn topo(nodes: &[Node]) -> Vec<usize> {
    let mut kids = vec![vec![]; nodes.len()];
    let mut st = vec![];
    for (i, n) in nodes.iter().enumerate() {
        match n.parent { Some(p) => kids[p].push(i), None => st.push(i) }
    }
    st.reverse();
    let mut o = vec![];
    while let Some(i) = st.pop() {
        o.push(i);
        st.extend(kids[i].iter().rev());
    }
    o
}
