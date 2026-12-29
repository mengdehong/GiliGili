use crate::common::*;

#[test]
fn tv_bangumi_and_film_follows_show_status_filters_and_account_prompts() -> Result<(), String> {
    let (_root, mut tv) = guest_with_device(true, false, false, true, Some(540))?;
    for (rail, follows_id, sign_in_prompt) in [
        ("id:rail-anime", "id:anime-follows", "登录后查看我的追番"),
        ("id:rail-film", "id:film-follows", "登录后查看我的追剧"),
    ] {
        expect(&mut tv, rail)?;
        tv.press(rail)?;
        tv.wait_for("id:channel-option-1")?;
        assert!(tv.screen().id("id:channel-option-2").is_err());
        assert!(!tv.shows("时间表"));
        tv.wait_for(follows_id)?;
        tv.press(follows_id)?;
        tv.wait_for("id:channel-bar")?;
        tv.wait_for("id:library-sign-in")?;
        assert!(tv.shows(sign_in_prompt) && tv.shows("登录主账号"));
        assert!(tv.shows("全部") && tv.shows("想看") && tv.shows("在看") && tv.shows("看过"));
        tv.press("id:follow-2")?;
        assert!(tv.screen().accessibility_state("id:follow-2")?.selected);
        tv.press("id:follow-1")?;
        assert!(tv.screen().accessibility_state("id:follow-1")?.selected);
        let follow_h = tv
            .screen()
            .layout("id:follow-1")?
            .unwrap()
            .bounds
            .size
            .height
            .0;
        assert!(follow_h >= 34.);
        key(&mut tv, "back")?;
        assert!(tv.screen().accessibility_state("id:follow-2")?.selected);
        key(&mut tv, "back")?;
        assert!(tv.screen().accessibility_state("id:follow-0")?.selected);
        key(&mut tv, "back")?;
        tv.wait_for("id:channel-option-0")?;
        assert!(
            tv.screen()
                .accessibility_state("id:channel-option-0")?
                .selected
        );
    }
    Ok(())
}
