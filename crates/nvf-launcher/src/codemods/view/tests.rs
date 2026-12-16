use super::*;

#[test]
fn deep_link_opens_a_confirmation_in_the_browser_before_persisting_or_fetching() {
    let uri = std::ffi::OsString::from("nvforever://add-source?github=Community/CodeMods");
    let handoff = cli_source(["--add-source".into(), uri]).unwrap();
    assert_link_confirmation(Browser::from_cli(handoff.clone()));
    let mut running = Browser::default();
    running.receive_cli(handoff.unwrap());
    assert!(!running.can_receive_cli());
    assert_link_confirmation(running);
}

#[test]
fn incoming_link_waits_for_manual_source_entry() {
    let mut browser = Browser {
        enter_source: Some("draft".into()),
        ..Browser::default()
    };
    assert!(!browser.can_receive_cli());
    browser.enter_source = None;
    assert!(browser.can_receive_cli());
}

fn assert_link_confirmation(mut browser: Browser) {
    let ctx = egui::Context::default();
    let home = EngineHome::new(
        std::env::temp_dir().join(format!("nvf-codemod-ui-{}", uuid::Uuid::new_v4())),
    );
    let mut painted = Vec::new();
    for n in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 560.0),
            )),
            time: Some(f64::from(n) * 0.1),
            focused: true,
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| browser.page(ui, Some(&home), ""));
        for shape in &out.shapes {
            collect_words(&shape.shape, &mut painted);
        }
        out.drop_without_applying_deltas();
    }
    assert!(painted
        .iter()
        .any(|text| text == "Third-Party Source (Community/CodeMods)"));
    assert!(painted.iter().any(|text| text == "Add this source"));
    assert!(painted.iter().any(|text| text == "Cancel"));
    assert!(browser.refresh.is_none());
    assert!(!home.root.exists());
}

fn collect_words(shape: &egui::Shape, words: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(text) => words.push(text.galley.text().to_owned()),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect_words(shape, words)),
        _ => {}
    }
}
