use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_IMAGE_DATA_BYTES: usize = 20 * 1024 * 1024;
const MAX_RIG_BIN_BYTES: usize = 32 * 1024 * 1024;

pub fn figures_dir(root: &Path) -> PathBuf {
    root.join("local-data").join("figures")
}

pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn make_id(prefix: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{prefix}_{ts}")
}

fn sanitize_name(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return fallback.to_owned();
    }
    trimmed.chars().take(40).collect()
}

pub fn list_figures(root: &Path) -> Vec<Value> {
    let dir = figures_dir(root);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut items: Vec<(u64, Value)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(path.join("meta.json")) else {
            continue;
        };
        let Ok(meta) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let id = meta["id"].as_str().unwrap_or("");
        if !is_valid_id(id) {
            continue;
        }
        let created = meta["createdAt"].as_u64().unwrap_or(0);
        items.push((created, meta));
    }
    items.sort_by(|a, b| b.0.cmp(&a.0));
    items.into_iter().map(|(_, v)| v).collect()
}

pub fn import_image(root: &Path, name: &str, data_url: &str) -> Result<Value, String> {
    if data_url.len() > MAX_IMAGE_DATA_BYTES {
        return Err("图片体积过大（请小于 15MB）".into());
    }
    let valid_prefix = data_url.starts_with("data:image/png;base64,")
        || data_url.starts_with("data:image/webp;base64,")
        || data_url.starts_with("data:image/gif;base64,")
        || data_url.starts_with("data:image/jpeg;base64,");
    if !valid_prefix {
        return Err("仅支持 PNG、WebP、GIF 或 JPG 图片".into());
    }

    let id = make_id("img");
    let dir = figures_dir(root).join(&id);
    fs::create_dir_all(&dir).map_err(|_| "创建目录失败")?;

    let created_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let display_name = sanitize_name(name, "自定义图片");
    let meta = json!({
        "id": id,
        "mode": format!("custom:{id}"),
        "name": display_name,
        "kind": "image",
        "createdAt": created_at,
    });

    fs::write(dir.join("image.dataurl"), data_url).map_err(|_| "写入图片失败")?;
    fs::write(
        dir.join("meta.json"),
        serde_json::to_string_pretty(&meta).map_err(|_| "序列化失败")?,
    )
    .map_err(|_| "写入元数据失败")?;
    Ok(meta)
}

pub fn import_live2d(
    root: &Path,
    name: &str,
    model3_json: &str,
    rig_json: &str,
    rig_bin_b64: &str,
    atlas_data_url: &str,
) -> Result<Value, String> {
    if rig_bin_b64.len() > MAX_RIG_BIN_BYTES || atlas_data_url.len() > MAX_IMAGE_DATA_BYTES {
        return Err("模型体积过大".into());
    }
    let _: Value = serde_json::from_str(model3_json).map_err(|_| "model3.json 格式无效")?;
    let _: Value = serde_json::from_str(rig_json).map_err(|_| "rig.json 格式无效")?;
    if !atlas_data_url.starts_with("data:image/") {
        return Err("缺少有效的纹理贴图".into());
    }

    let id = make_id("l2d");
    let dir = figures_dir(root).join(&id);
    fs::create_dir_all(&dir).map_err(|_| "创建目录失败")?;

    let created_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let display_name = sanitize_name(name, "自定义 Live2D");
    let meta = json!({
        "id": id,
        "mode": format!("custom:{id}"),
        "name": display_name,
        "kind": "live2d",
        "createdAt": created_at,
    });

    fs::write(dir.join("model3.json"), model3_json).map_err(|_| "写入 model3.json 失败")?;
    fs::write(dir.join("rig.json"), rig_json).map_err(|_| "写入 rig.json 失败")?;
    fs::write(dir.join("rig.bin.b64"), rig_bin_b64).map_err(|_| "写入 rig.bin 失败")?;
    fs::write(dir.join("atlas.dataurl"), atlas_data_url).map_err(|_| "写入贴图失败")?;
    fs::write(
        dir.join("meta.json"),
        serde_json::to_string_pretty(&meta).map_err(|_| "序列化失败")?,
    )
    .map_err(|_| "写入元数据失败")?;
    Ok(meta)
}

pub fn load_figure(root: &Path, id: &str) -> Result<Value, String> {
    if !is_valid_id(id) {
        return Err("无效的形象 ID".into());
    }
    let dir = figures_dir(root).join(id);
    let raw_meta = fs::read_to_string(dir.join("meta.json")).map_err(|_| "未找到该形象")?;
    let meta: Value = serde_json::from_str(&raw_meta).map_err(|_| "形象元数据损坏")?;
    match meta["kind"].as_str().unwrap_or("") {
        "image" => {
            let data_url =
                fs::read_to_string(dir.join("image.dataurl")).map_err(|_| "读取图片失败")?;
            Ok(json!({
                "meta": meta,
                "kind": "image",
                "dataUrl": data_url,
            }))
        }
        "live2d" => {
            let model3_raw =
                fs::read_to_string(dir.join("model3.json")).map_err(|_| "读取 model3 失败")?;
            let rig_raw = fs::read_to_string(dir.join("rig.json")).map_err(|_| "读取 rig 失败")?;
            let rig_bin_b64 =
                fs::read_to_string(dir.join("rig.bin.b64")).map_err(|_| "读取 rig.bin 失败")?;
            let atlas_data_url =
                fs::read_to_string(dir.join("atlas.dataurl")).map_err(|_| "读取贴图失败")?;
            let model3: Value =
                serde_json::from_str(&model3_raw).map_err(|_| "model3.json 损坏")?;
            let rig_meta: Value = serde_json::from_str(&rig_raw).map_err(|_| "rig.json 损坏")?;
            Ok(json!({
                "meta": meta,
                "kind": "live2d",
                "model3": model3,
                "rigMeta": rig_meta,
                "rigBinB64": rig_bin_b64,
                "atlasDataUrl": atlas_data_url,
            }))
        }
        _ => Err("不支持的形象类型".into()),
    }
}

pub fn delete_figure(root: &Path, id: &str) -> Result<(), String> {
    if !is_valid_id(id) {
        return Err("无效的形象 ID".into());
    }
    let dir = figures_dir(root).join(id);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|_| "删除形象失败")?;
    }
    Ok(())
}
