//! 剪贴板多媒体读取：支持直接粘贴图片与视频文件。
//!
//! Windows 剪贴板里：
//!   - 截图 / 复制的图片在 CF_BITMAP / PNG 格式里 → arboard 读出 RGBA → 编码 PNG data URL
//!   - 复制的视频文件（资源管理器 Ctrl+C）在 CF_HDROP 里 → Win32 DragQueryFileW 取路径
//!
//! 两者分开探测：先文件（视频/图片文件），再位图（截图），避免把文件误当图片。

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum PasteAttachment {
    /// 已编码为 data URL 的图片，可直接作为 image_url 发送
    Image { data_url: String, name: String },
    /// 视频文件路径（当前多模态接口对视频支持不一，作为附件随消息附带）
    Video { path: String, name: String },
}

impl PasteAttachment {
    pub fn label(&self) -> &str {
        match self {
            PasteAttachment::Image { name, .. } | PasteAttachment::Video { name, .. } => name,
        }
    }
}

pub fn is_video_file(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("mp4" | "mov" | "avi" | "mkv" | "webm" | "m4v" | "wmv" | "flv" | "ts")
    )
}

pub fn is_image_file(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp")
    )
}

/// 读取剪贴板里的图片编码为 PNG data URL。
pub fn read_image_data_url() -> Option<String> {
    let img = arboard::Clipboard::new().ok()?.get_image().ok()?;
    let rgba = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into())?;
    let dynamic = image::DynamicImage::ImageRgba8(rgba);
    let mut buf = Cursor::new(Vec::new());
    dynamic.write_to(&mut buf, image::ImageFormat::Png).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(buf.into_inner());
    Some(format!("data:image/png;base64,{b64}"))
}

/// 读取剪贴板中 CF_HDROP 的文件列表（资源管理器复制的文件）。
#[cfg(target_os = "windows")]
pub fn read_clipboard_files() -> Vec<PathBuf> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};

    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP.0.into()).is_err() || OpenClipboard(None).is_err() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Ok(HANDLE(ptr)) = GetClipboardData(CF_HDROP.0.into())
            && !ptr.is_null()
        {
            let hdrop = HDROP(ptr);
            let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len + 1];
                let n = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
                out.push(PathBuf::from(String::from_utf16_lossy(&buf[..n])));
            }
            DragFinish(hdrop);
        }
        let _ = CloseClipboard();
        out
    }
}

#[cfg(not(target_os = "windows"))]
pub fn read_clipboard_files() -> Vec<PathBuf> {
    Vec::new()
}

/// Ctrl+V 时调用：优先取文件（视频 / 图片文件），其次取位图截图。
pub fn read_paste_attachments() -> Vec<PasteAttachment> {
    let mut out = Vec::new();
    for path in read_clipboard_files() {
        if is_video_file(&path) {
            out.push(PasteAttachment::Video {
                name: path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "视频".into()),
                path: path.to_string_lossy().into_owned(),
            });
        } else if is_image_file(&path)
            && let Ok(bytes) = std::fs::read(&path)
        {
            let mime = match path.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase().as_str() {
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                "gif" => "image/gif",
                "bmp" => "image/bmp",
                _ => "image/png",
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            out.push(PasteAttachment::Image {
                name: path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "图片".into()),
                data_url: format!("data:{mime};base64,{b64}"),
            });
        }
    }
    if out.is_empty()
        && let Some(data_url) = read_image_data_url()
    {
        out.push(PasteAttachment::Image {
            name: "剪贴板截图".into(),
            data_url,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn recognizes_video_and_image_extensions() {
        assert!(is_video_file(Path::new("demo.MP4")));
        assert!(is_video_file(Path::new("C:/tmp/a.mkv")));
        assert!(!is_video_file(Path::new("a.png")));
        assert!(is_image_file(Path::new("a.JPG")));
        assert!(!is_image_file(Path::new("a.mp4")));
    }

    #[test]
    fn attachment_serializes_to_camel_case_json() {
        let img = PasteAttachment::Image {
            data_url: "data:image/png;base64,AAA".into(),
            name: "截图.png".into(),
        };
        let j = serde_json::to_value(&img).unwrap();
        assert_eq!(j["kind"], "image");
        assert_eq!(j["dataUrl"], "data:image/png;base64,AAA");
        assert_eq!(j["name"], "截图.png");

        let vid = PasteAttachment::Video {
            path: "C:/tmp/a.mp4".into(),
            name: "a.mp4".into(),
        };
        let v = serde_json::to_value(&vid).unwrap();
        assert_eq!(v["kind"], "video");
        assert_eq!(v["path"], "C:/tmp/a.mp4");
    }
}
