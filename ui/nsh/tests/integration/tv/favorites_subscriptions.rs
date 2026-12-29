use crate::common::*;

#[test]
fn tv_guest_favorites_entry_routes_cleanly_to_account_and_restores_media_library()
-> Result<(), String> {
    let (_tv_root, mut tv) = guest_with_device(true, false, true, true, Some(540))?;
    expect(&mut tv, "id:rail-account")?;
    tv.press("id:rail-account")?;
    expect(&mut tv, "id:media-library")?;
    expect(&mut tv, "id:mine-favorites")?;
    tv.press("id:mine-favorites")?;
    expect(&mut tv, "id:login-refresh")?;
    assert!(tv.screen().id("id:login-qr").is_err());
    key(&mut tv, "back")?;
    expect(&mut tv, "id:media-library")?;
    expect(&mut tv, "id:mine-history")?;
    tv.press("id:mine-history")?;
    expect(&mut tv, "id:grid-empty")?;
    expect(&mut tv, "id:history-find")?;
    assert!(tv.screen().id("id:history-edit").is_err());
    Ok(())
}
