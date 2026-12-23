//! The release list of the ticad repository and version comparison (REQ_UI_272, ARCH_UI_015).
//! Nothing here contacts anything: the replies are fixtures, one recorded and the others written
//! for the cases the recorded one does not have.

use ticad_project::update_feed::{MAX_RELEASE_LIST_BYTES, ReleaseList, ReleaseListError, Version, parse_tag};

/// The reply to `GET /repos/Derrick-Derrickson/ticad/releases`, recorded unchanged on 2026-12-23
/// with one unauthenticated request. It holds v0.3.0, v0.2.0 and v0.1.0.
const RECORDED: &[u8] = include_bytes!("fixtures/releases.json");

/// A made-up reply in the same shape, with a draft, a pre-release and versions whose text order
/// differs from their version order, which the recorded reply does not have.
const REPLY: &str = r###"[
  {
    "url": "https://api.github.com/repos/Derrick-Derrickson/ticad/releases/5",
    "id": 5, "node_id": "RE_5", "tag_name": "v1.3.0", "target_commitish": "main",
    "name": "ticad 1.3.0 (draft)", "draft": true, "prerelease": false,
    "created_at": "2027-03-01T09:00:00Z", "published_at": null,
    "html_url": "https://github.com/Derrick-Derrickson/ticad/releases/tag/untagged-5",
    "author": { "login": "maintainer", "id": 1, "site_admin": false },
    "assets": [], "body": "Not out yet."
  },
  {
    "url": "https://api.github.com/repos/Derrick-Derrickson/ticad/releases/4",
    "id": 4, "node_id": "RE_4", "tag_name": "v1.3.0-rc.1", "target_commitish": "main",
    "name": "ticad 1.3.0 release candidate", "draft": false, "prerelease": true,
    "created_at": "2027-02-20T09:00:00Z", "published_at": "2027-02-20T10:00:00Z",
    "html_url": "https://github.com/Derrick-Derrickson/ticad/releases/tag/v1.3.0-rc.1",
    "author": { "login": "maintainer", "id": 1, "site_admin": false },
    "assets": [], "body": "Please test."
  },
  {
    "url": "https://api.github.com/repos/Derrick-Derrickson/ticad/releases/2",
    "id": 2, "node_id": "RE_2", "tag_name": "v1.2.0", "target_commitish": "main",
    "name": "ticad 1.2.0", "draft": false, "prerelease": false,
    "created_at": "2027-01-10T09:00:00Z", "published_at": "2027-01-10T10:00:00Z",
    "html_url": "https://github.com/Derrick-Derrickson/ticad/releases/tag/v1.2.0",
    "author": { "login": "maintainer", "id": 1, "site_admin": false },
    "assets": [ { "name": "ticad.tar.gz", "size": 1024, "download_count": 7 } ],
    "body": "Changes \u2014 see the notes.", "reactions": { "total_count": 2 }
  },
  {
    "url": "https://api.github.com/repos/Derrick-Derrickson/ticad/releases/3",
    "id": 3, "node_id": "RE_3", "tag_name": "v1.10.0", "target_commitish": "main",
    "name": "ticad 1.10.0", "draft": false, "prerelease": false,
    "created_at": "2027-02-01T09:00:00Z", "published_at": "2027-02-01T10:00:00Z",
    "html_url": "https://github.com/Derrick-Derrickson/ticad/releases/tag/v1.10.0",
    "author": null, "assets": [], "body": null
  },
  {
    "url": "https://api.github.com/repos/Derrick-Derrickson/ticad/releases/1",
    "id": 1, "node_id": "RE_1", "tag_name": "v1.0.0", "target_commitish": "main",
    "name": null, "draft": false, "prerelease": false,
    "created_at": "2026-12-01T09:00:00Z", "published_at": "2026-12-01T10:00:00Z",
    "html_url": "https://github.com/Derrick-Derrickson/ticad/releases/tag/v1.0.0",
    "author": null, "assets": [], "body": ""
  }
]"###;

fn tags(releases: &[&ticad_project::update_feed::Release]) -> Vec<String> {
    releases.iter().map(|r| r.tag.clone()).collect()
}

/// One release entry with the fields ticad reads.
fn entry(tag: &str, prerelease: bool, page: &str) -> String {
    format!(
        r#"{{"tag_name":"{tag}","draft":false,"prerelease":{prerelease},"published_at":"2027-01-01T00:00:00Z","html_url":"{page}"}}"#
    )
}

fn version(text: &str) -> Version {
    parse_tag(text).unwrap()
}

// req: REQ_UI_272
#[test]
fn req_ui_272_release_list_reports_newer_release() {
    let list = ReleaseList::parse(RECORDED).unwrap();
    let newer = list.newer_than(&version("0.1.0"));
    assert_eq!(tags(&newer), ["v0.3.0", "v0.2.0"]);
    assert_eq!(newer[0].version, Version::new(0, 3, 0));
    assert_eq!(newer[0].page, "https://github.com/Derrick-Derrickson/ticad/releases/tag/v0.3.0");
    assert_eq!(newer[0].published_at.as_deref(), Some("2026-12-10T18:30:08Z"));
    assert!(list.newer_than(&version("0.3.0")).is_empty());
    assert_eq!(list.newer_than(&version("0.0.0")).len(), 3);

    let list = ReleaseList::parse(REPLY.as_bytes()).unwrap();
    // Version order, not text or list order: 1.10.0 is above 1.2.0.
    let newer = list.newer_than(&version("1.0.0"));
    assert_eq!(tags(&newer), ["v1.10.0", "v1.2.0"]);
    assert_eq!(newer[0].version, Version::new(1, 10, 0));
    assert_eq!(newer[0].page, "https://github.com/Derrick-Derrickson/ticad/releases/tag/v1.10.0");
    assert_eq!(newer[0].published_at.as_deref(), Some("2027-02-01T10:00:00Z"));
    assert_eq!(tags(&list.newer_than(&version("1.2.0"))), ["v1.10.0"]);
    assert!(list.newer_than(&version("1.10.0")).is_empty());
    assert!(list.newer_than(&version("2.0.0")).is_empty());
}

#[test]
fn release_list_ignores_drafts_and_prereleases_by_default() {
    let list = ReleaseList::parse(REPLY.as_bytes()).unwrap();
    assert_eq!(tags(&list.newer_than(&version("1.2.0"))), ["v1.10.0"]);
    // Asking for pre-releases adds them, never drafts.
    assert_eq!(
        tags(&list.newer_than_with_prereleases(&version("1.2.0"))),
        ["v1.10.0", "v1.3.0-rc.1"]
    );
    // Either the flag or a pre-release tag marks a pre-release.
    let page = "https://example.invalid/r";
    let text = format!("[{},{}]", entry("v2.0.0", true, page), entry("v2.1.0-beta", false, page));
    let list = ReleaseList::parse(text.as_bytes()).unwrap();
    assert!(list.newer_than(&version("1.0.0")).is_empty());
    assert_eq!(tags(&list.newer_than_with_prereleases(&version("1.0.0"))), ["v2.1.0-beta", "v2.0.0"]);
    // A release is newer than its own release candidate.
    let text = format!("[{}]", entry("v1.0.0", false, page));
    let list = ReleaseList::parse(text.as_bytes()).unwrap();
    assert_eq!(tags(&list.newer_than(&version("1.0.0-rc.1"))), ["v1.0.0"]);
}

#[test]
fn release_list_rejects_malformed_document_without_panic() {
    let deep_array = "[".repeat(100_000);
    let deep_object = r#"[{"tag_name":"#.to_string() + &r#"{"a":"#.repeat(100_000);
    let bad: [&[u8]; 15] = [
        b"",
        b"not json",
        b"<html>rate limited</html>",
        br#"{"message":"Not Found"}"#,
        b"null",
        b"[1,2,3]",
        br#"[["v9.0.0",false,false,null,"https://a"]]"#,
        b"[{}]",
        b"[{\"tag_name\":\"v1.0.0\"}]",
        br#"[{"tag_name":1,"draft":false,"prerelease":false,"html_url":"https://a"}]"#,
        br#"[{"tag_name":"v1","draft":"no","prerelease":false,"html_url":"https://a"}]"#,
        b"[] trailing",
        b"\xff\xfe[]",
        deep_array.as_bytes(),
        deep_object.as_bytes(),
    ];
    for document in bad {
        let result = ReleaseList::parse(document);
        assert!(matches!(result, Err(ReleaseListError::Malformed(_))), "{result:?}");
    }
    // Every truncation of a good reply is refused.
    let good = REPLY.trim_end().as_bytes();
    for end in 0..good.len() {
        assert!(ReleaseList::parse(&good[..end]).is_err(), "cut at {end}");
    }
    let huge = vec![b' '; MAX_RELEASE_LIST_BYTES + 1];
    assert_eq!(ReleaseList::parse(&huge), Err(ReleaseListError::TooLarge));

    // Deep nesting in a field ticad does not read is skipped without overflowing the stack.
    let nest = "[".repeat(100_000) + &"]".repeat(100_000);
    let known = entry("v2.0.0", false, "https://example.invalid/r");
    let text = format!("[{},\"extra\":{nest}}}]", &known[..known.len() - 1]);
    let list = ReleaseList::parse(text.as_bytes()).unwrap();
    assert_eq!(tags(&list.newer_than(&version("1.0.0"))), ["v2.0.0"]);

    // An entry that is not a version, or whose page is not a web address, is left out; the rest
    // of the list is still read.
    let page = "https://example.invalid/r";
    let text = format!(
        "[{},{},{},{},{},{},{},{}]",
        entry("nightly", false, page),
        entry("v99999999999999999999.0.0", false, page),
        entry("v3.0.0", false, "file:///etc/passwd"),
        entry("v3.1.0", false, "javascript:alert(1)"),
        entry("v3.2.0", false, "https://example.invalid/a b"),
        entry("v3.3.0", false, "http://example.invalid/r"),
        entry("v3.4.0", false, r"https://example.invalid/a\u001bb"),
        entry("v2.0.0", false, page),
    );
    let list = ReleaseList::parse(text.as_bytes()).unwrap();
    assert_eq!(tags(&list.newer_than_with_prereleases(&version("1.0.0"))), ["v2.0.0"]);
    assert!(ReleaseList::parse(b"[]").unwrap().newer_than(&version("1.0.0")).is_empty());
    // The publication date may be left out as well as null.
    let text = format!(r#"[{{"tag_name":"v2.0.0","draft":false,"prerelease":false,"html_url":"{page}"}}]"#);
    let list = ReleaseList::parse(text.as_bytes()).unwrap();
    assert_eq!(list.newer_than(&version("1.0.0"))[0].published_at, None);
}

#[test]
fn tag_with_and_without_v_prefix_compare_equal() {
    assert_eq!(parse_tag("v1.2.3"), parse_tag("1.2.3"));
    assert_eq!(parse_tag("V1.2.3"), parse_tag("1.2.3"));
    assert_eq!(parse_tag("v1.2.3"), Some(Version::new(1, 2, 3)));
    assert_eq!(parse_tag("vv1.2.3"), None);
    assert_eq!(parse_tag("1.2"), None);
    let page = "https://example.invalid/r";
    let text = format!("[{},{}]", entry("v1.2.3", false, page), entry("1.2.3", false, page));
    let list = ReleaseList::parse(text.as_bytes()).unwrap();
    assert!(list.newer_than(&version("v1.2.3")).is_empty());
    assert!(list.newer_than(&version("1.2.3")).is_empty());
    assert_eq!(list.newer_than(&version("1.2.2")).len(), 2);
    // Build metadata does not make a release newer.
    let text = format!("[{}]", entry("v1.2.3+linux", false, page));
    let list = ReleaseList::parse(text.as_bytes()).unwrap();
    assert!(list.newer_than(&version("1.2.3")).is_empty());
}
