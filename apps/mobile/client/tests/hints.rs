//! Isolated public data only. Do not print candidate text, tokens or URLs.
mod common;

use common::{guest, public};
use mobile_client::{
    catalog,
    search::hints::{Source, load},
};

#[test]
#[ignore = "requires public network access"]
fn public_hints() -> Result<(), &'static str> {
    let (_roots, app) = guest()?;
    for (source, term) in [
        (Source::Hot, ""),
        (Source::Discovery, ""),
        (Source::Suggestions, "Rust"),
    ] {
        let rows = public(load(&app, source, term))?;
        eprintln!("{source:?} rows={}", rows.len());
        if rows.is_empty() || rows.len() > 30 {
            return Err("unexpected hint count");
        }
    }
    if !public(catalog::search_history(&app))?.is_empty() {
        return Err("hints unexpectedly created a local search");
    }
    Ok(())
}
