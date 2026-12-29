use std::collections::BTreeSet;

#[test]
fn manifest_and_nsh_claim_the_same_explicit_web_hosts() {
    let manifest = include_str!("../../../../apps/android/app/src/main/AndroidManifest.xml");
    let hosts: BTreeSet<_> = manifest
        .split("android:host=\"")
        .skip(1)
        .filter_map(|attribute| attribute.split_once('"').map(|(value, _)| value))
        .collect();
    let links = ui_nsh::incoming_links();
    let claimed: BTreeSet<_> = links.web().iter().map(|link| link.host()).collect();
    assert_eq!(hosts, claimed);
    assert_eq!(claimed.len(), mobile_client::incoming::web_hosts().count());
    assert!(!manifest.contains("autoVerify=\"true\""));
    assert!(!manifest.contains("android:host=\"*"));
    assert!(links.schemes().is_empty());
    assert!(links.check("https://example.org/").is_err());
    assert!(links.check("file:///tmp/file").is_err());
}
