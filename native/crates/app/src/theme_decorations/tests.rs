use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Decorations, read};

/// The decorations `document` gives in the extension folder of the test `name`.
fn decorations(name: &str, document: Value) -> (PathBuf, Decorations) {
    let folder = std::env::temp_dir().join(format!("rscode-decorations-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("decorations.json"), document.to_string()).unwrap();
    let decorations = read(&folder, "decorations.json").unwrap();
    assert!(read(&folder, "../decorations.json").is_err());
    std::fs::remove_dir_all(&folder).unwrap();
    (folder, decorations)
}

#[test]
fn reads_images_colors_and_labels() {
    let (folder, decorations) = decorations("read", json!({
        "wallpaper": "images/a.png",
        "scanlines": "#5A461E0F",
        "paneFrame": "#6B5A2E",
        "paneLabels": { "editor": "Main", "panel": 3 },
        "squareCorners": true,
        "uiFont": ["JetBrains Mono"]
    }));
    assert_eq!(decorations.wallpaper.as_deref(), Some(&*folder.join("images/a.png")));
    assert_eq!(decorations.pane_wallpaper, None);
    assert!(decorations.scanlines.is_some() && decorations.pane_frame.is_some() && decorations.square_corners);
    assert_eq!(decorations.pane_labels.into_iter().collect::<Vec<_>>(), [("editor".to_string(), "Main".to_string())]);
    assert_eq!(decorations.ui_font, ["JetBrains Mono"]);
}

#[test]
fn leaves_out_paths_outside_the_extension() {
    let (_folder, decorations) = decorations("paths", json!({ "wallpaper": "../a.png", "vignette": "/etc/a.png", "grain": "./images/a.png" }));
    assert_eq!((decorations.wallpaper, decorations.vignette), (None, None));
    assert!(decorations.grain.is_some());
}

#[test]
fn settings_turn_each_decoration_off() {
    let (_folder, theme) = decorations("settings", json!({ "wallpaper": "a.png", "paneWallpaper": "b.png", "vignette": "c.png", "grain": "d.png", "scanlines": "#000000", "paneFrame": "#000000", "squareCorners": true, "uiFont": ["A"] }));
    let with = |changed: &'static str, value: Value| theme.with_settings(move |name| if name == changed { value.clone() } else { Value::Null });
    assert_eq!(with("", Value::Null), Some(theme.clone()));
    assert_eq!(with("enabled", json!(false)), None);
    assert_eq!(with("wallpaper", json!(false)).unwrap(), Decorations { wallpaper: None, pane_wallpaper: None, ..theme.clone() });
    assert_eq!(with("scanlines", json!(false)).unwrap(), Decorations { scanlines: None, ..theme.clone() });
    assert_eq!(with("grain", json!(false)).unwrap(), Decorations { grain: None, ..theme.clone() });
    assert_eq!(with("paneFrames", json!(false)).unwrap(), Decorations { pane_frame: None, ..theme.clone() });
    assert_eq!(with("squareCorners", json!(false)).unwrap(), Decorations { square_corners: false, ..theme.clone() });
    assert_eq!(with("uiFont", json!(false)).unwrap(), Decorations { ui_font: Vec::new(), ..theme.clone() });
    assert_eq!(with("vignette", json!(0.5)).unwrap(), Decorations { vignette_strength: 0.5, ..theme.clone() });
    assert_eq!(with("vignette", json!(0)).unwrap(), Decorations { vignette: None, vignette_strength: 0., ..theme.clone() });
}
