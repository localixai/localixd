//! A harness icon (S5): what is kept, what is refused, and whose icon wins.

use localixd_config::icon::{IconProblem, check_icon};
use serde_json::json;

use super::support::{config, def, ids, merged, sourced};

fn svg(inner: &str, attributes: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"{attributes}>{inner}</svg>"#
    )
}

fn harness_with(icon: &str) -> String {
    format!("[[harness]]\nid = \"mine\"\nname = \"Mine\"\nargv = [\"mine\"]\nicon = {icon:?}")
}

fn problem(icon: &str) -> String {
    check_icon(icon).unwrap_err().to_string()
}

#[test]
fn takes_an_svg_after_whitespace_and_an_xml_prolog_with_local_references() {
    check_icon(&svg(r#"<path d="M0 0h16v16z"/>"#, "")).unwrap();
    check_icon(&format!("  \n<?xml version=\"1.0\"?>\n{}", svg("", ""))).unwrap();
    let used = svg(
        r##"<defs><path id="a" d="M0 0"/></defs><use href="#a"/><use xlink:href='#a'/>"##,
        "",
    );
    check_icon(&used).unwrap();
}

#[test]
fn refuses_what_is_not_a_standalone_svg_or_is_too_large() {
    assert_eq!(
        check_icon("<html><svg></svg></html>"),
        Err(IconProblem::NotSvg)
    );
    assert_eq!(check_icon("<svgx></svgx>"), Err(IconProblem::NotSvg));
    assert_eq!(
        check_icon("<!DOCTYPE svg><svg></svg>"),
        Err(IconProblem::NotSvg)
    );
    assert_eq!(
        problem(&svg(&" ".repeat(16 * 1024), "")),
        "is larger than 16 KiB"
    );
}

#[test]
fn refuses_elements_that_run_code_style_or_embed_in_any_case() {
    for element in [
        "script",
        "SCRIPT",
        "foreignObject",
        "foreignobject",
        "style",
    ] {
        let found = problem(&svg(&format!("<{element}>x</{element}>"), ""));
        assert_eq!(found, format!("holds a <{element}> element"));
    }
    for element in ["iframe", "Object", "embed"] {
        assert!(problem(&svg(&format!("<{element} src=\"x\"/>"), "")).starts_with("holds a <"));
    }
}

#[test]
fn refuses_event_attributes_javascript_and_outside_references() {
    assert_eq!(
        problem(&svg("", r#" onload="x()""#)),
        "holds an event attribute (onload)"
    );
    assert!(
        problem(&svg(r#"<path ONCLICK = "x()"/>"#, "")).starts_with("holds an event attribute")
    );
    assert!(problem("<svg/onload=x()>").starts_with("holds an event attribute"));
    assert_eq!(
        problem(&svg("<a>JavaScript:alert(1)</a>", "")),
        "holds a javascript: address"
    );
    for href in [
        r#"href="https://example.com/a.svg#x""#,
        "xlink:href='data:image/png;base64,AA'",
        "href=other.svg",
        r##"HREF="#""##,
        r#"href="""#,
    ] {
        let found = problem(&svg(&format!("<use {href}/>"), ""));
        assert!(
            found.contains("to something other than a #fragment"),
            "{href}: {found}"
        );
    }
}

#[test]
fn refuses_a_bad_icon_in_the_persons_file_naming_the_harness() {
    let bad = config(&harness_with(&svg("<script>1</script>", "")));
    let error = merged(&bad, &[], &[]).unwrap_err().to_string();
    assert!(
        error.starts_with("harness mine: its icon holds a <script>"),
        "{error}"
    );
    let extended =
        config("[[harness]]\nid = \"mine\"\nextends = \"added\"\nicon = \"<b>not svg</b>\"");
    let added = [def(
        json!({ "id": "added", "name": "Added", "argv": ["/agents/added"] }),
    )];
    let error = merged(&extended, &added, &[]).unwrap_err().to_string();
    assert_eq!(error, "harness mine: its icon does not start with <svg");
    let good = config(&harness_with(&svg(r#"<path d="M0 0"/>"#, "")));
    assert_eq!(ids(&merged(&good, &[], &[]).unwrap()), ["mine"]);
}

#[test]
fn the_registrys_icon_is_kept_and_the_persons_own_wins_over_it() {
    let registry = svg(r#"<path d="M1 1"/>"#, "");
    let found = vec![
        def(
            json!({ "id": "agent-one", "name": "Agent One", "argv": ["agent-one", "--acp"], "icon": registry }),
        ),
        def(json!({ "id": "agent-two", "name": "Agent Two", "argv": ["agent-two", "--acp"] })),
    ];
    let own = svg(r#"<circle r="8"/>"#, "");
    let config = config(&format!(
        "[[harness]]\nid = \"agent-one\"\nextends = \"agent-one\"\nicon = {own:?}"
    ));
    let none = sourced(&super::support::config(""), &[], &found).unwrap();
    let icons: Vec<Option<String>> = none
        .iter()
        .map(|each| each.definition.icon.as_ref().map(ToString::to_string))
        .collect();
    assert_eq!(icons, [Some(registry), None]);
    let merged = sourced(&config, &[], &found).unwrap();
    assert_eq!(merged[0].definition.icon.as_ref().unwrap().as_str(), own);
}

#[test]
fn refuses_url_to_anything_but_a_fragment_a_document_type_and_import() {
    check_icon(&svg(r#"<path fill="url(#g)"/>"#, "")).unwrap();
    assert!(problem(&svg(r#"<path fill="url(https://example.com/x)"/>"#, "")).contains("url()"));
    assert!(
        problem(&svg(r#"<path style="fill: url( '//example.com/x')"/>"#, "")).contains("url()")
    );
    assert!(problem(r#"<svg><!DOCTYPE x [<!ENTITY a "b">]></svg>"#).contains("document type"));
    assert!(problem(&svg(r#"<g>@import "x.css"</g>"#, "")).contains("@import"));
}
