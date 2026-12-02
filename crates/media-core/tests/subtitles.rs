use media_core::playback::SubtitlePolicy;

#[test]
fn default_policy_selects_against_the_available_tracks_and_volume() {
    assert_eq!(SubtitlePolicy::Off.select([false, true], true), None);
    assert_eq!(
        SubtitlePolicy::PreferManual.select([true, false], false),
        Some(1)
    );
    assert_eq!(
        SubtitlePolicy::PreferManual.select([true, true], false),
        Some(0)
    );
    assert_eq!(
        SubtitlePolicy::SkipAutomatic.select([true, false], false),
        Some(1)
    );
    assert_eq!(SubtitlePolicy::SkipAutomatic.select([true], true), None);
    assert_eq!(SubtitlePolicy::WhenMuted.select([true], false), None);
    assert_eq!(SubtitlePolicy::WhenMuted.select([true], true), Some(0));
    assert_eq!(
        SubtitlePolicy::WhenMuted.select([true, false], false),
        Some(1)
    );
    assert_eq!(SubtitlePolicy::WhenMuted.select([], true), None);
}
