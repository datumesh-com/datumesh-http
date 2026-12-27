//! `DATUMESH_CACHE_MB` (provisional): the megabytes of answers and lists the engine keeps between requests.
//! `config::cache_mb_of(Option<String>) -> Result<usize, ConfigError>`: None is `DEFAULT_CACHE_MB` (256); "0" is
//! allowed (keeps nothing); a non-number, a negative number, "1.5", an empty text or a number whose byte count
//! overflows is an error naming `DATUMESH_CACHE_MB`. `MeshBuilder::cache_megabytes(mb)` passes `mb` * 1 MiB, saturating,
//! to the engine's `cache_bytes`; its effect on `MemoStats` is tested through a mesh in local (`tests/cache_mb.rs` of
//! datumesh-local), since a mesh over a store is built there without a database. Names are provisional.

use datumesh_http::config::{cache_mb_of, DEFAULT_CACHE_MB};

fn of(v: &str) -> Result<usize, String> {
    cache_mb_of(Some(v.to_string())).map_err(|e| e.to_string())
}

#[test]
fn the_default_is_256() {
    assert_eq!(DEFAULT_CACHE_MB, 256);
    assert_eq!(cache_mb_of(None).unwrap(), 256);
}

#[test]
fn a_value_set_is_taken() {
    assert_eq!(of("1"), Ok(1));
    assert_eq!(of("64"), Ok(64));
    assert_eq!(of("4096"), Ok(4096));
}

#[test]
fn zero_is_allowed() {
    assert_eq!(of("0"), Ok(0));
}

#[test]
fn a_wrong_value_is_an_error_naming_the_variable() {
    for bad in ["", "abc", "-1", "1.5", "1e3", " 5", "5 ", "0x10", &"9".repeat(40), &usize::MAX.to_string()] {
        let e = of(bad).unwrap_err();
        assert!(e.contains("DATUMESH_CACHE_MB"), "{bad:?}: {e}");
    }
}
