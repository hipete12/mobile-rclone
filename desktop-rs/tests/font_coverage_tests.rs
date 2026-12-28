use egui::{Context, FontFamily, RawInput, Rect};
use mobile_rclone_desktop::fonts::{
    build_multilingual_font_definitions, check_missing_chars, find_best_parseable_face,
    install_multilingual_fonts,
};

#[test]
fn multilingual_fonts_load_and_cover_chinese_japanese_korean_and_unicode() {
    let (defs, report) = build_multilingual_font_definitions();
    eprintln!("Loaded {} fallback system font(s):", report.loaded.len());
    for info in &report.loaded {
        eprintln!(
            "  - [{}] {} -> {} (face #{})",
            info.slot,
            info.key,
            info.path.display(),
            info.face_index
        );
    }

    assert!(
        !report.loaded.is_empty(),
        "expected at least one OS fallback font to be discovered and loaded"
    );

    // Comprehensive real-world filenames & document text across world scripts:
    // Simplified Chinese, Traditional Chinese (incl. Bopomofo), Japanese (Hiragana, Katakana,
    // Halfwidth Katakana, Common & Rare Kanji/Kokuji, JP punctuation), CJK Ext-A,
    // Korean Hangul, European/Cyrillic/Greek/Vietnamese, Arabic, Hebrew, Devanagari, Thai, Symbols.
    let samples = [
        (
            "Simplified Chinese",
            "中文测试 简体备份文件夹 电脑照片 资料库 《年度报告》【已加密】、。！？",
        ),
        (
            "Traditional Chinese + Bopomofo",
            "繁體中文 檔案總管 電腦備份 圖片庫 臺灣 香港 ㄅㄆㄇㄈ",
        ),
        (
            "Japanese (Hiragana + Katakana + Halfwidth + Kanji/Kokuji + Punctuation)",
            "日本語ファイル あいうえお アイウエオ ｱｲｳｴｵ 「写真・動画」『設定』 働く 込む 咲く 桜 畑 辻 々 〆 〇 〜 ー",
        ),
        ("CJK Extension A", "㐀 㑇 䶵"),
        ("Korean Hangul", "한국어 파일 탐색기 사진 백업 폴더"),
        (
            "European / Cyrillic / Greek / Vietnamese",
            "Привет мир Ελληνικά Tiếng Việt Café naïve Straße Łódź",
        ),
        ("Arabic & Hebrew", "مرحبا بالعالم שלום עולם"),
        ("Devanagari & Thai", "नमस्ते दुनिया สวัสดีชาวโลก"),
        ("Symbols & Circled Numbers", "★ → ← ✓ × • ① ② ③"),
    ];

    // Check BOTH Proportional (Explorer / UI) and Monospace (Text Editor)!
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        for (label, text) in samples {
            let missing = check_missing_chars(&defs, family.clone(), text);
            assert!(
                missing.is_empty(),
                "Missing glyphs in {:?} for {}: {:?}",
                family,
                label,
                missing
            );
        }
    }

    // Verify egui::Context installs and lays out all multilingual strings with zero panics.
    let ctx = Context::default();
    let _ = install_multilingual_fonts(&ctx);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
        ..Default::default()
    };
    let out = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            for (_, text) in samples {
                ui.label(text);
                ui.monospace(text);
            }
        });
    });
    assert!(!out.shapes.is_empty(), "egui must emit rendered text shapes");
}

#[test]
fn corrupt_font_bytes_are_rejected_without_panicking() {
    assert_eq!(find_best_parseable_face(b"", &['中']), None);
    assert_eq!(
        find_best_parseable_face(b"not a valid truetype or opentype font file", &['あ', '中']),
        None
    );
    assert_eq!(
        find_best_parseable_face(&[0u8; 128], &['한']),
        None
    );
}
