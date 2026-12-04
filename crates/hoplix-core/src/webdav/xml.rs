use std::time::SystemTime;

use crate::date_time::{parse_http_date, system_time};
use crate::xml::{self, Element};
use crate::{Error, ErrorKind, Result};

// Constants

const DAV: &str = "DAV:";
const OWNCLOUD: &str = "http://owncloud.org/ns";

// Types

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Resource {
    pub href: String,
    pub display_name: Option<String>,
    pub length: Option<u64>,
    pub modified: Option<SystemTime>,
    pub collection: bool,
    pub etag: Option<String>,
    pub owncloud: bool,
    pub status: Option<u16>,
    pub prop_statuses: Vec<u16>,
}

// Multistatus

pub(crate) fn parse_multistatus(data: &[u8]) -> Result<Vec<Resource>> {
    let text = std::str::from_utf8(data).map_err(|_| malformed("not UTF-8"))?;
    let root = xml::parse(text).map_err(|error| malformed(&error.to_string()))?;
    if !root.is(DAV, "multistatus") {
        return Err(malformed("not a multistatus response"));
    }
    Ok(root
        .children_in(DAV, "response")
        .filter_map(resource)
        .collect())
}

fn resource(response: &Element) -> Option<Resource> {
    let href = response.child_in(DAV, "href")?.text.trim().to_string();
    let mut resource = Resource {
        href,
        status: response
            .child_in(DAV, "status")
            .and_then(|status| status_code(&status.text)),
        ..Resource::default()
    };
    for propstat in response.children_in(DAV, "propstat") {
        let Some(status) = propstat
            .child_in(DAV, "status")
            .and_then(|status| status_code(&status.text))
        else {
            continue;
        };
        resource.prop_statuses.push(status);
        if !(200..300).contains(&status) {
            continue;
        }
        let Some(prop) = propstat.child_in(DAV, "prop") else {
            continue;
        };
        for property in &prop.children {
            let value = property.text.trim();
            match (property.namespace.as_str(), property.name.as_str()) {
                (DAV, "getcontentlength") => resource.length = value.parse().ok(),
                (DAV, "getlastmodified") => {
                    resource.modified = parse_http_date(value).and_then(system_time)
                }
                (DAV, "resourcetype") => {
                    resource.collection = property.child_in(DAV, "collection").is_some();
                }
                (DAV, "displayname") if !value.is_empty() => {
                    resource.display_name = Some(property.text.clone());
                }
                (DAV, "getetag") if !value.is_empty() => {
                    resource.etag = Some(value.to_string());
                }
                (OWNCLOUD, "id" | "fileid") => resource.owncloud = true,
                _ => {}
            }
        }
    }
    Some(resource)
}

fn status_code(line: &str) -> Option<u16> {
    line.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
}

fn malformed(detail: &str) -> Error {
    Error::new(
        ErrorKind::Other,
        format!("invalid WebDAV response: {detail}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    const APACHE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:ns0="DAV:">
<D:response xmlns:lp1="DAV:" xmlns:lp2="http://apache.org/dav/props/">
<D:href>/dav/demo/</D:href>
<D:propstat>
<D:prop>
<lp1:resourcetype><D:collection/></lp1:resourcetype>
<lp1:getlastmodified>Sun, 15 Mar 2026 13:00:00 GMT</lp1:getlastmodified>
<lp1:getetag>"1000-5b1"</lp1:getetag>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
<D:propstat>
<D:prop>
<ns0:displayname/>
<ns0:getcontentlength/>
</D:prop>
<D:status>HTTP/1.1 404 Not Found</D:status>
</D:propstat>
</D:response>
<D:response xmlns:lp1="DAV:" xmlns:lp2="http://apache.org/dav/props/">
<D:href>/dav/demo/a%20b%20%26%20c%23.txt</D:href>
<D:propstat>
<D:prop>
<lp1:resourcetype/>
<lp1:getcontentlength>1234</lp1:getcontentlength>
<lp1:getlastmodified>Sun, 15 Mar 2026 12:00:00 GMT</lp1:getlastmodified>
<lp1:getetag>"4d2-5b1"</lp1:getetag>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
</D:response>
</D:multistatus>
"#;

    const NEXTCLOUD: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns"><d:response><d:href>/remote.php/dav/files/demo/Documents/</d:href><d:propstat><d:prop><d:getlastmodified>Sun, 15 Mar 2026 13:00:00 GMT</d:getlastmodified><d:resourcetype><d:collection/></d:resourcetype><d:getetag>&quot;65f4a2b1c3d4e&quot;</d:getetag><oc:id>00000042ocabcdef</oc:id></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat><d:propstat><d:prop><d:getcontentlength/><d:displayname/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response><d:response><d:href>/remote.php/dav/files/demo/Documents/Gr%c3%bc%c3%9fe.md</d:href><d:propstat><d:prop><d:getlastmodified>Sun, 15 Mar 2026 12:00:00 GMT</d:getlastmodified><d:getcontentlength>42</d:getcontentlength><d:resourcetype/><d:getetag>&quot;abc&quot;</d:getetag><d:displayname>Grüße.md</d:displayname></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;

    fn at(seconds: u64) -> Option<SystemTime> {
        UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
    }

    #[test]
    fn apache_listings_are_parsed() {
        let resources = parse_multistatus(APACHE.as_bytes()).expect("valid");
        assert_eq!(resources.len(), 2);
        let folder = &resources[0];
        assert_eq!(folder.href, "/dav/demo/");
        assert!(folder.collection && !folder.owncloud);
        assert_eq!(folder.length, None);
        assert_eq!(folder.display_name, None);
        assert_eq!(folder.modified, at(1_773_579_600));
        assert_eq!(folder.prop_statuses, [200, 404]);
        let file = &resources[1];
        assert_eq!(file.href, "/dav/demo/a%20b%20%26%20c%23.txt");
        assert!(!file.collection);
        assert_eq!(file.length, Some(1234));
        assert_eq!(file.etag.as_deref(), Some("\"4d2-5b1\""));
        assert_eq!(file.modified, at(1_773_576_000));
    }

    #[test]
    fn nextcloud_listings_are_parsed() {
        let resources = parse_multistatus(NEXTCLOUD.as_bytes()).expect("valid");
        assert_eq!(resources.len(), 2);
        assert!(resources[0].owncloud && resources[0].collection);
        assert_eq!(resources[0].etag.as_deref(), Some("\"65f4a2b1c3d4e\""));
        assert_eq!(resources[1].display_name.as_deref(), Some("Grüße.md"));
        assert_eq!(resources[1].length, Some(42));
    }

    #[test]
    fn namespaces_decide_not_prefixes() {
        let text = r#"<multistatus xmlns="DAV:"><response><href>/a</href>
            <propstat><prop xmlns:x="urn:other">
            <x:getcontentlength>99</x:getcontentlength>
            <getcontentlength xmlns="DAV:">7</getcontentlength>
            <resourcetype><x:collection/></resourcetype>
            </prop><status>HTTP/1.1 200 OK</status></propstat></response>
            <x:response xmlns:x="urn:other"><href>/ignored</href></x:response>
            </multistatus>"#;
        let resources = parse_multistatus(text.as_bytes()).expect("valid");
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0].length, Some(7));
        assert!(!resources[0].collection);
    }

    #[test]
    fn entities_cdata_comments_and_missing_props() {
        let text = "<?xml version='1.0'?><!-- comment --><D:multistatus xmlns:D='DAV:'>\
            <D:response><D:href><![CDATA[/a&b/]]></D:href></D:response>\
            <D:response><D:href>/x&amp;y&#47;&#x7a;</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>\
            <D:response><D:propstat><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>\
            </D:multistatus>";
        let resources = parse_multistatus(text.as_bytes()).expect("valid");
        assert_eq!(resources.len(), 2);
        assert_eq!(resources[0].href, "/a&b/");
        assert_eq!(resources[0].length, None);
        assert_eq!(resources[1].href, "/x&y/z");
        assert_eq!(resources[1].status, Some(404));
    }

    #[test]
    fn broken_documents_are_refused() {
        for text in [
            "",
            "plain text",
            "<D:multistatus xmlns:D=\"DAV:\">",
            "<a></b>",
            "<a/><b/>",
            "<!DOCTYPE x [<!ENTITY e \"boom\">]><a>&e;</a>",
            "<a x=1/>",
            "<multistatus xmlns=\"urn:other\"/>",
            "<a><!-- open",
        ] {
            assert!(parse_multistatus(text.as_bytes()).is_err(), "{text}");
        }
        assert!(parse_multistatus(&[0xff, 0xfe]).is_err());
    }
}
