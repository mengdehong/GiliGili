use nsh_testing::Headless;

pub const INPUT: &str = "id:settings-width-input";
pub const BROWSE: &str = "id:settings-browse-width";
pub const SEARCH: &str = "id:settings-search-width";

pub fn appearance(ui: &mut Headless) -> Result<(), String> {
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-1")?;
    ui.press("id:settings-cat-1")?;
    ui.wait_for(BROWSE)?;
    Ok(())
}

pub fn change(ui: &mut Headless, id: &str, text: &str) -> Result<(), String> {
    ui.press(id)?;
    ui.clear(INPUT)?;
    if !text.is_empty() {
        ui.type_text(INPUT, text)?;
    }
    ui.submit(INPUT)?;
    ui.wait_for("text:已保存")?;
    Ok(())
}
