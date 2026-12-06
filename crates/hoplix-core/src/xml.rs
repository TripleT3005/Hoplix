use std::borrow::Cow;

use quick_xml::NsReader;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::name::ResolveResult;

use crate::{Error, ErrorKind, Result};

// Constants

const MAX_DEPTH: usize = 128;
// Each element costs a few hundred bytes in the tree, so this keeps a hostile
// 64 MiB WebDAV listing to a few hundred MB instead of several GB, while
// honest servers send about 8 elements per entry: about 250 000 entries fit.
const MAX_ELEMENTS: usize = 2_000_000;

// Types

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Element {
    pub namespace: String,
    pub name: String,
    pub text: String,
    pub children: Vec<Self>,
}

// Queries

impl Element {
    pub(crate) fn is(&self, namespace: &str, name: &str) -> bool {
        self.namespace == namespace && self.name == name
    }

    pub(crate) fn child_in(&self, namespace: &str, name: &str) -> Option<&Self> {
        self.children.iter().find(|child| child.is(namespace, name))
    }

    pub(crate) fn children_in<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
    ) -> impl Iterator<Item = &'a Self> {
        self.children
            .iter()
            .filter(move |child| child.is(namespace, name))
    }
}

// Parsing

pub(crate) fn parse(text: &str) -> Result<Element> {
    parse_limited(text, MAX_ELEMENTS)
}

fn parse_limited(text: &str, max_elements: usize) -> Result<Element> {
    let mut reader = NsReader::from_str(text.trim_start_matches('\u{feff}'));
    let mut stack: Vec<Element> = Vec::new();
    let mut root = None;
    let mut elements = 0;
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(malformed)?;
        if matches!(event, Event::Start(_) | Event::Empty(_)) {
            elements += 1;
            if elements > max_elements {
                return Err(invalid(&format!(
                    "more than {max_elements} elements, the document is too large"
                )));
            }
        }
        match event {
            Event::Start(start) => {
                if stack.len() >= MAX_DEPTH {
                    return Err(invalid("too deeply nested"));
                }
                stack.push(element(&namespace, &start)?);
            }
            Event::Empty(start) => attach(&mut stack, &mut root, element(&namespace, &start)?)?,
            Event::End(_) => {
                let element = stack.pop().ok_or_else(|| invalid("unexpected end tag"))?;
                attach(&mut stack, &mut root, element)?;
            }
            Event::Text(content) => {
                add_text(&mut stack, &content.xml10_content().map_err(malformed)?)?
            }
            Event::CData(content) => add_text(&mut stack, &content.decode().map_err(malformed)?)?,
            Event::GeneralRef(reference) => add_text(&mut stack, &resolve(&reference)?)?,
            Event::DocType(_) => return Err(invalid("document type declarations are not allowed")),
            Event::Decl(_) | Event::PI(_) | Event::Comment(_) => {}
            Event::Eof => break,
        }
    }
    if !stack.is_empty() {
        return Err(invalid("unclosed element"));
    }
    root.ok_or_else(|| invalid("no root element"))
}

fn element(namespace: &ResolveResult, start: &BytesStart) -> Result<Element> {
    for attribute in start.attributes() {
        attribute.map_err(malformed)?;
    }
    let namespace = match namespace {
        ResolveResult::Bound(namespace) => String::from_utf8_lossy(namespace.into_inner()),
        ResolveResult::Unbound | ResolveResult::Unknown(_) => Cow::Borrowed(""),
    };
    let name = start.local_name();
    let name = std::str::from_utf8(name.into_inner()).map_err(|_| invalid("element name"))?;
    Ok(Element {
        namespace: namespace.into_owned(),
        name: name.to_string(),
        ..Element::default()
    })
}

fn resolve(reference: &BytesRef) -> Result<String> {
    if let Some(character) = reference.resolve_char_ref().map_err(malformed)? {
        return Ok(character.to_string());
    }
    let name = reference.decode().map_err(malformed)?;
    resolve_predefined_entity(&name)
        .map(str::to_string)
        .ok_or_else(|| invalid("unknown entity"))
}

fn add_text(stack: &mut [Element], text: &str) -> Result<()> {
    match stack.last_mut() {
        Some(top) => top.text.push_str(text),
        None if !text.trim().is_empty() => return Err(invalid("text outside the root element")),
        None => {}
    }
    Ok(())
}

fn attach(stack: &mut [Element], root: &mut Option<Element>, element: Element) -> Result<()> {
    match stack.last_mut() {
        Some(parent) => parent.children.push(element),
        None if root.is_none() => *root = Some(element),
        None => return Err(invalid("several root elements")),
    }
    Ok(())
}

// Errors

fn malformed(error: impl std::fmt::Display) -> Error {
    invalid(&error.to_string())
}

fn invalid(detail: &str) -> Error {
    Error::new(ErrorKind::Other, format!("invalid XML: {detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_become_trees() {
        let root = parse(
            "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- note -->\
             <a:Root xmlns:a=\"urn:x\" attr='1>2'><Name> spaced &amp; &lt;b&gt; &#x41;&#66; </Name>\
             <Empty/><Item>1</Item><Item><![CDATA[<raw>]]></Item></a:Root>",
        )
        .expect("parsing failed");
        assert!(root.is("urn:x", "Root"));
        let text_of = |name| root.child_in("", name).map(|child| child.text.as_str());
        assert_eq!(text_of("Name"), Some(" spaced & <b> AB "));
        assert_eq!(text_of("Empty"), Some(""));
        let items: Vec<&str> = root
            .children_in("", "Item")
            .map(|item| item.text.as_str())
            .collect();
        assert_eq!(items, ["1", "<raw>"]);
        assert_eq!(text_of("Missing"), None);
    }

    #[test]
    fn namespaces_decide_not_prefixes() {
        let root =
            parse("<x:a xmlns:x=\"DAV:\" xmlns=\"urn:d\"><b/><y:c xmlns:y=\"DAV:\"/><z:d/></x:a>")
                .expect("valid");
        assert!(root.is("DAV:", "a"));
        assert!(root.child_in("urn:d", "b").is_some());
        assert_eq!(root.children_in("DAV:", "c").count(), 1);
        assert!(root.child_in("", "d").is_some());
    }

    #[test]
    fn attributes_are_checked() {
        let root = parse("<a title='x > y' other=\"&lt;\"><b/></a>").expect("valid");
        assert_eq!(root.name, "a");
        assert_eq!(root.children.len(), 1);
        for text in ["<a x=1/>", "<a x='1' x='2'/>", "<a x='1/>"] {
            assert!(parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn malformed_documents_are_refused() {
        let deep = "<a>".repeat(MAX_DEPTH + 1) + &"</a>".repeat(MAX_DEPTH + 1);
        for text in [
            "",
            "<a>",
            "<a></b>",
            "<a/><b/>",
            "text<a/>",
            "<a>&unknown;</a>",
            "<a>&amp</a>",
            "<!DOCTYPE a [<!ENTITY x \"y\">]><a>&x;</a>",
            "<a><![CDATA[x</a>",
            "<>",
            deep.as_str(),
        ] {
            assert!(parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn documents_with_too_many_elements_are_refused() {
        let document = |count: usize| format!("<a>{}</a>", "<b/>".repeat(count - 1));
        let root = parse_limited(&document(5), 5).expect("parsing failed");
        assert_eq!(root.children.len(), 4);
        let error = parse_limited(&document(6), 5).expect_err("parsed");
        assert_eq!(
            error.detail(),
            "invalid XML: more than 5 elements, the document is too large"
        );
        assert!(parse_limited("<a><b></b><b></b></a>", 2).is_err());
    }
}
