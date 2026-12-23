//! FBX를 읽어 같은 내용의 GLB로 바꾼다. 단위는 미터, 축은 Y-up으로 통일한다.
use crate::glb::{Clip, Glb, Res, Trs};
use glam::{Mat4, Quat, Vec3};
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;

fn trs(t: &ufbx::Transform) -> Trs {
    Trs {
        t: Vec3::new(t.translation.x as f32, t.translation.y as f32, t.translation.z as f32),
        r: Quat::from_xyzw(t.rotation.x as f32, t.rotation.y as f32, t.rotation.z as f32, t.rotation.w as f32).normalize(),
        s: Vec3::new(t.scale.x as f32, t.scale.y as f32, t.scale.z as f32),
    }
}
fn mat(m: &ufbx::Matrix) -> Mat4 {
    let f = |x: f64| x as f32;
    Mat4::from_cols_array(&[f(m.m00), f(m.m10), f(m.m20), 0., f(m.m01), f(m.m11), f(m.m21), 0., f(m.m02), f(m.m12), f(m.m22), 0., f(m.m03), f(m.m13), f(m.m23), 1.])
}

pub fn load(path: &Path, fps: f32) -> Res<Glb> {
    let opts = ufbx::LoadOpts {
        target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
        target_unit_meters: 1.0,
        space_conversion: ufbx::SpaceConversion::ModifyGeometry,
        geometry_transform_handling: ufbx::GeometryTransformHandling::ModifyGeometry,
        inherit_mode_handling: ufbx::InheritModeHandling::HelperNodes,
        generate_missing_normals: true,
        ..Default::default()
    };
    let sc = ufbx::load_file(path.to_str().ok_or("경로에 읽을 수 없는 문자가 있습니다")?, opts)
        .map_err(|e| format!("FBX를 읽지 못했습니다: {}", e.description))?;
    let mut g = Glb::new();
    // ufbx의 노드는 부모가 항상 먼저 나온다. 0번은 가상의 최상위 노드다.
    let mut map: HashMap<u32, usize> = HashMap::new();
    for n in sc.nodes.iter() {
        if n.is_root { continue; }
        let p = n.parent.as_ref().and_then(|p| map.get(&p.element.typed_id).copied());
        let i = g.add_node(&n.element.name, p, trs(&n.local_transform));
        map.insert(n.element.typed_id, i);
    }
    let mut mats: HashMap<u32, usize> = HashMap::new();
    let mut imgs: HashMap<u32, Option<usize>> = HashMap::new();
    let dir = path.parent().unwrap_or(Path::new("."));
    for n in sc.nodes.iter() {
        let Some(m) = &n.mesh else { continue };
        let ni = map[&n.element.typed_id];
        let skin = m.skin_deformers.iter().next();
        let mut remap = vec![0u16; skin.map_or(0, |s| s.clusters.len())];
        if let Some(s) = skin {
            let (mut joints, mut ibm) = (vec![], vec![]);
            for (ci, c) in s.clusters.iter().enumerate() {
                if let Some(b) = &c.bone_node {
                    remap[ci] = joints.len() as u16;
                    joints.push(map[&b.element.typed_id]);
                    ibm.push(mat(&c.geometry_to_bone));
                }
            }
            if !joints.is_empty() {
                let si = g.add_skin(&joints, &ibm);
                g.json["nodes"][ni]["skin"] = json!(si);
            }
        }
        #[derive(Default)]
        struct Buf { p: Vec<f32>, n: Vec<f32>, uv: Vec<f32>, j: Vec<[u16; 4]>, w: Vec<f32>, idx: Vec<u32>, seen: HashMap<[u32; 9], u32> }
        let mut bufs: Vec<Buf> = (0..m.materials.len().max(1)).map(|_| Buf::default()).collect();
        let mut tri = vec![];
        for (fi, face) in m.faces.iter().enumerate() {
            if face.num_indices < 3 { continue; }
            let mi = if m.face_material.len() > 0 { m.face_material[fi] as usize } else { 0 };
            let b = &mut bufs[mi.min(m.materials.len().max(1) - 1)];
            let nt = ufbx::triangulate_face_vec(&mut tri, m, *face) as usize;
            for &ix in &tri[..nt * 3] {
                let ix = ix as usize;
                let p = m.vertex_position[ix];
                let nn = m.vertex_normal[ix];
                let uv = if m.vertex_uv.exists { let u = m.vertex_uv[ix]; [u.x as f32, 1. - u.y as f32] } else { [0.; 2] };
                let v = m.vertex_indices[ix];
                let pf = [p.x as f32, p.y as f32, p.z as f32];
                let nf = Vec3::new(nn.x as f32, nn.y as f32, nn.z as f32).normalize_or(Vec3::Y).to_array();
                let key = [v, pf[0].to_bits(), pf[1].to_bits(), pf[2].to_bits(), nf[0].to_bits(), nf[1].to_bits(), nf[2].to_bits(), uv[0].to_bits(), uv[1].to_bits()];
                let next = (b.p.len() / 3) as u32;
                let id = *b.seen.entry(key).or_insert(next);
                if id == next {
                    b.p.extend(pf);
                    b.n.extend(nf);
                    b.uv.extend(uv);
                    if let Some(s) = skin {
                        let sv = &s.vertices[v as usize];
                        let mut w: Vec<(u16, f32)> = (0..sv.num_weights).filter_map(|k| {
                            let x = &s.weights[(sv.weight_begin + k) as usize];
                            s.clusters[x.cluster_index as usize].bone_node.as_ref()?;
                            Some((remap[x.cluster_index as usize], x.weight as f32))
                        }).collect();
                        w.sort_by(|a, b| b.1.total_cmp(&a.1));
                        w.truncate(4);
                        let sum: f32 = w.iter().map(|x| x.1).sum();
                        let (mut jj, mut ww) = ([0u16; 4], [0f32; 4]);
                        if sum > 0. { for (k, x) in w.iter().enumerate() { jj[k] = x.0; ww[k] = x.1 / sum; } } else { ww[0] = 1.; }
                        b.j.push(jj);
                        b.w.extend(ww);
                    }
                }
                b.idx.push(id);
            }
        }
        let mut prims = vec![];
        for (mi, b) in bufs.iter().enumerate() {
            if b.idx.is_empty() { continue; }
            let mut at = json!({"POSITION": g.push_f32(&b.p, "VEC3", true), "NORMAL": g.push_f32(&b.n, "VEC3", false), "TEXCOORD_0": g.push_f32(&b.uv, "VEC2", false)});
            if skin.is_some() && g.json["nodes"][ni]["skin"].is_u64() {
                at["JOINTS_0"] = json!(g.push_joints(&b.j));
                at["WEIGHTS_0"] = json!(g.push_f32(&b.w, "VEC4", false));
            }
            let mut p = json!({"attributes":at,"indices":g.push_u32(&b.idx)});
            if mi < m.materials.len() {
                let mm = &m.materials[mi];
                let id = mm.element.typed_id;
                if !mats.contains_key(&id) {
                    let c = mm.pbr.base_color.value_vec4;
                    let tex = mm.pbr.base_color.texture.as_ref().and_then(|t| texture(&mut g, &mut imgs, t, dir));
                    let ntex = mm.pbr.normal_map.texture.as_ref().and_then(|t| texture(&mut g, &mut imgs, t, dir));
                    let col = if tex.is_some() { [1.; 4] } else { [c.x as f32, c.y as f32, c.z as f32, 1.] };
                    let k = g.add_material(&mm.element.name, col);
                    if let Some(t) = tex { g.json["materials"][k]["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index":t}); }
                    if let Some(t) = ntex { g.json["materials"][k]["normalTexture"] = json!({"index":t}); }
                    mats.insert(id, k);
                }
                p["material"] = json!(mats[&id]);
            }
            prims.push(p);
        }
        if !prims.is_empty() {
            let mi = g.add_mesh(&n.element.name, prims);
            g.json["nodes"][ni]["mesh"] = json!(mi);
        }
    }
    let count = g.nodes().len();
    let rest: Vec<Trs> = g.nodes().iter().map(|n| n.rest).collect();
    for st in sc.anim_stacks.iter() {
        let len = st.time_end - st.time_begin;
        if len <= 0. { continue; }
        let nf = (len * fps as f64).round() as usize + 1;
        let mut frames = vec![rest.clone(); nf];
        for n in sc.nodes.iter() {
            if n.is_root { continue; }
            let i = map[&n.element.typed_id];
            for (f, fr) in frames.iter_mut().enumerate() {
                fr[i] = trs(&ufbx::evaluate_transform(&st.anim, n, st.time_begin + f as f64 / fps as f64));
            }
        }
        let which: Vec<usize> = (0..count).filter(|i| frames.iter().any(|f| f[*i] != rest[*i])).collect();
        if !which.is_empty() {
            g.add_clip(&Clip { name: st.element.name.to_string(), fps, frames }, &which);
        }
    }
    Ok(g)
}

fn texture(g: &mut Glb, cache: &mut HashMap<u32, Option<usize>>, t: &ufbx::Texture, dir: &Path) -> Option<usize> {
    if let Some(x) = cache.get(&t.element.typed_id) { return *x; }
    let mut data: Vec<u8> = t.content.to_vec();
    if data.is_empty() {
        let rel = t.relative_filename.replace('\\', "/");
        let base = rel.rsplit('/').next().unwrap_or("").to_string();
        data = [dir.join(&rel), dir.join(&base)].iter().find_map(|p| std::fs::read(p).ok()).unwrap_or_default();
    }
    let mime = if data.starts_with(b"\x89PNG") { Some("image/png") } else if data.starts_with(&[0xFF, 0xD8]) { Some("image/jpeg") } else { None };
    let r = mime.map(|m| {
        let v = g.push_view(&data);
        g.arr("images").push(json!({"name":t.element.name.to_string(),"mimeType":m,"bufferView":v}));
        let i = g.arr("images").len() - 1;
        g.arr("textures").push(json!({"source":i}));
        g.arr("textures").len() - 1
    });
    if r.is_none() { eprintln!("경고: 텍스처를 찾지 못했습니다: {}", t.relative_filename); }
    cache.insert(t.element.typed_id, r);
    r
}
