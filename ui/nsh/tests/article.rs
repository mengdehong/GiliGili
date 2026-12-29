//! The search results change. Check actions available on any readable article
//! and exercise the discussion panel if comments are enabled.
mod common;
use common::*;

#[test]
#[ignore = "reads a real public article with the NSH engine"]
fn remote_reading_and_return() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live()?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "search")?;
    expect(&mut ui, "id:search-input")?;
    ui.type_text("id:search-input", "Rust")
        .map_err(|_| "keyword")?;
    ui.submit("id:search-input").map_err(|_| "submit")?;
    expect(&mut ui, "id:search-categories")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:category-5")
        .map_err(|_| "select article category")?;
    wait_selected(&mut ui, "id:category-5").map_err(|_| "article category")?;
    expect(&mut ui, "id:video-card-2")?;
    for card in ["id:video-card-2", "id:video-card-1", "id:video-card-0"] {
        ui.press(card).map_err(|_| "article")?;
        expect(&mut ui, "id:article")?;
        ui.wait_until(
            "article response",
            std::time::Duration::from_secs(15),
            |s| {
                s.id("id:article-body").is_ok()
                    || s.texts().iter().any(|t| {
                        matches!(
                            *t,
                            "重试"
                                | "此内容需要登录后查看"
                                | "没有权限查看此内容"
                                | "暂时无法查看此内容"
                                | "暂时无法读取内容，请稍后重试"
                        )
                    })
            },
        )
        .map_err(|_| "article response")?;
        if ui.screen().id("id:article-body").is_ok() {
            break;
        }
        key(&mut ui, "back")?;
        expect(&mut ui, "id:video-card-2")?;
    }
    assert!(ui.screen().id("id:article-body").is_ok());
    for step in ["pageDown", "tab", "ok"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "text:正文字号")?;
    for step in ["down", "ok", "menu"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "text:目录与链接")?;
    key(&mut ui, "back")?;
    if ui.screen().id("id:article-comments").is_ok() {
        key(&mut ui, "right")?;
        expect(&mut ui, "text:热门评论  ⇅")?;
        key(&mut ui, "back")?;
        assert!(ui.screen().id("id:article-body").is_ok());
    }
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:article-body").is_err());
    expect(&mut ui, "id:video-card-2")?;
    assert!(
        ui.screen()
            .accessibility_state("id:category-5")
            .is_ok_and(|s| s.selected)
    );
    Ok(())
}
