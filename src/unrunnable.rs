//! A stored function this build can read but never run (0.7.1, item 8): a Python function's descriptor
//! (`code.lang` `python`) in a build without datumesh-core's `python` feature, which core refuses to parse.
//!
//! Such a descriptor is read as a *stand-in*: a descriptor of a stored function (`code.lang` `stored`) with the
//! original's `inputs` and `signature`, parsed and checked by core as any descriptor. So the engine answers only the
//! cells the store holds (a cell with no version is `not_covered`, nothing is evaluated), and the signature, the
//! arguments and the inputs are the function's own. The stand-in's [`FunctionDescriptor::hash`] is NOT the
//! function's: whatever is keyed by the function takes the hash it was found by (the binding's, the pin's), never
//! the stand-in's. A descriptor core parses is returned as parsed, Python or not.

use datumesh_core::json::{self, Value};
use datumesh_core::{sha256_hex, FunctionDescriptor};

/// The descriptor of `bytes` as this build reads it: core's parse, or, when core refuses a Python function's
/// descriptor, its stand-in (see the module). Core's error otherwise.
pub(crate) fn descriptor(bytes: &[u8]) -> datumesh_core::Result<FunctionDescriptor> {
    match FunctionDescriptor::from_json(bytes) {
        Ok(d) => Ok(d),
        Err(e) => stand_in(bytes).ok_or(e),
    }
}

/// Whether `d` is a stand-in made by [`descriptor`] for the function `fn_hash` (a hash that is not its own).
pub(crate) fn is_stand_in(d: &FunctionDescriptor, fn_hash: &str) -> bool {
    d.lang == "stored" && d.hash() != fn_hash
}

/// The function hash of descriptor bytes core cannot parse: SHA-256 of the JCS form of the JSON (what core's parse
/// would hash for a descriptor in canonical form). `None` when they are not JSON.
pub(crate) fn jcs_hash(bytes: &[u8]) -> Option<String> {
    json::parse(bytes).ok().map(|v| sha256_hex(&v.to_jcs()))
}

/// The stand-in of a Python function's descriptor: exactly the members `code`, `inputs` and `signature`, with
/// `code.lang` `python`; `None` for anything else, or when its inputs or signature do not parse.
fn stand_in(bytes: &[u8]) -> Option<FunctionDescriptor> {
    let Value::Object(members) = json::parse(bytes).ok()? else { return None };
    let get = |k: &str| members.iter().find(|(m, _)| m == k).map(|(_, v)| v);
    if members.len() != 3 || get("code")?.get("lang")?.as_str() != Some("python") {
        return None;
    }
    let (inputs, signature) = (get("inputs")?.clone(), get("signature")?.clone());
    let code = Value::Object(vec![
        ("body".into(), Value::String(String::new())),
        ("lang".into(), Value::String("stored".into())),
    ]);
    FunctionDescriptor::from_value(&Value::Object(vec![
        ("code".into(), code),
        ("inputs".into(), inputs),
        ("signature".into(), signature),
    ]))
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn python(inputs: &str) -> Vec<u8> {
        let text = format!(
            r#"{{"code": {{"body": "def f():\n    return []\n", "lang": "python", "sandbox_checksum": "sha256:{}"}}, "inputs": [{inputs}], "signature": {{"args": {{"customer": {{"type": "string", "valid": false}}}}, "order": ["customer"], "returns": {{"type": "number", "unit": "1"}}}}}}"#,
            "0".repeat(64)
        );
        json::parse(text.as_bytes()).unwrap().to_jcs()
    }

    #[test]
    fn a_python_descriptor_is_read_as_a_stored_stand_in_with_its_signature_and_inputs() {
        let bytes = python(r#""example.org/a""#);
        let hash = jcs_hash(&bytes).unwrap();
        let d = descriptor(&bytes).unwrap();
        if d.lang == "python" {
            // A build with core's `python` feature parses it: no stand-in.
            assert_eq!(d.hash(), hash);
            return;
        }
        assert_eq!(d.lang, "stored");
        assert_eq!(d.inputs, vec!["example.org/a".to_string()]);
        assert!(d.signature.args.contains_key("customer"));
        assert!(is_stand_in(&d, &hash));
    }

    #[test]
    fn other_refusals_stand() {
        // Not JSON, another language that does not parse, a member too many, a bad signature.
        assert!(descriptor(b"not json").is_err());
        let other = String::from_utf8(python("")).unwrap().replace("\"python\"", "\"no such lang!\"");
        assert!(descriptor(other.as_bytes()).is_err());
        let extra = String::from_utf8(python("")).unwrap().replacen('{', "{\"x\":1,", 1);
        assert!(descriptor(extra.as_bytes()).is_err());
        let sig = String::from_utf8(python("")).unwrap().replace("\"number\"", "\"no-type\"");
        assert!(descriptor(sig.as_bytes()).is_err());
    }
}
