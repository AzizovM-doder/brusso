//! WSDL 1.1: each SOAP operation becomes a `POST` with a sample envelope built
//! from the types of the file itself. Imported schemas (`xsd:import` of
//! another file or address) are not fetched.

use roxmltree::{Document as Xml, Node as Element};

use super::{blank, blank_request, row, Collection, Node};
use crate::draft;

const WSDL: &str = "http://schemas.xmlsoap.org/wsdl/";
const SOAP11: &str = "http://schemas.xmlsoap.org/wsdl/soap/";
const SOAP12: &str = "http://schemas.xmlsoap.org/wsdl/soap12/";
const XSD: &str = "http://www.w3.org/2001/XMLSchema";

/// How deep a sample follows types inside types.
const MAX_LEVELS: usize = 8;
/// How many elements one sample may hold.
const MAX_ELEMENTS: usize = 400;

pub(super) fn recognizes(text: &str) -> bool {
    text.trim_start().starts_with('<') && text.contains(WSDL)
}

/// The part of `prefix:name` after the colon.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn children<'a, 'i>(
    element: Element<'a, 'i>,
    namespace: &'static str,
    name: &'static str,
) -> impl Iterator<Item = Element<'a, 'i>> {
    element
        .children()
        .filter(move |c| c.has_tag_name((namespace, name)))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

struct Types<'a, 'i> {
    root: Element<'a, 'i>,
    written: usize,
    out: String,
}

impl<'a, 'i> Types<'a, 'i> {
    /// A top-level declaration of the schemas, such as an element or a
    /// complex type.
    fn declared(&self, kind: &str, name: &str) -> Option<Element<'a, 'i>> {
        self.root
            .descendants()
            .filter(|n| n.has_tag_name((XSD, "schema")))
            .flat_map(|schema| schema.children())
            .find(|n| n.has_tag_name((XSD, kind)) && n.attribute("name") == Some(local(name)))
    }

    fn sample(kind: &str) -> &'static str {
        match local(kind) {
            "boolean" => "true",
            "int" | "integer" | "long" | "short" | "byte" | "unsignedInt" | "unsignedLong" => "0",
            "decimal" | "float" | "double" => "0.0",
            "date" => "2024-01-01",
            "dateTime" => "2024-01-01T00:00:00Z",
            _ => "?",
        }
    }

    /// Writes `<name>…</name>` as the declaration `element` describes it.
    fn element(&mut self, prefix: &str, element: Element<'a, 'i>, depth: usize) {
        let element = match element.attribute("ref") {
            Some(name) => match self.declared("element", name) {
                Some(found) => found,
                None => return,
            },
            None => element,
        };
        let Some(name) = element.attribute("name") else {
            return;
        };
        self.named(prefix, name, element, depth);
    }

    fn named(&mut self, prefix: &str, name: &str, element: Element<'a, 'i>, depth: usize) {
        if self.written >= MAX_ELEMENTS {
            return;
        }
        self.written += 1;
        let indent = "  ".repeat(depth + 2);
        let tag = format!("{prefix}{}", escape(name));
        let kind = element.attribute("type");
        let complex = children(element, XSD, "complexType")
            .next()
            .or_else(|| kind.and_then(|k| self.declared("complexType", k)));
        match complex {
            Some(complex) if depth < MAX_LEVELS => {
                self.out.push_str(&format!("{indent}<{tag}>\n"));
                self.fields(prefix, complex, depth + 1, 0);
                self.out.push_str(&format!("{indent}</{tag}>\n"));
            }
            _ => {
                let value = kind.map_or("?", Self::sample);
                self.out
                    .push_str(&format!("{indent}<{tag}>{value}</{tag}>\n"));
            }
        }
    }

    /// The elements inside a complex type, those of its base type first.
    fn fields(&mut self, prefix: &str, holder: Element<'a, 'i>, depth: usize, nesting: usize) {
        if nesting > MAX_LEVELS {
            return;
        }
        for child in holder.children().filter(Element::is_element) {
            match child.tag_name().name() {
                "element" => self.element(prefix, child, depth),
                "sequence" | "all" | "complexContent" | "simpleContent" => {
                    self.fields(prefix, child, depth, nesting + 1)
                }
                // Only one of a choice may be sent: the first.
                "choice" => {
                    if let Some(first) = children(child, XSD, "element").next() {
                        self.element(prefix, first, depth);
                    }
                }
                "extension" => {
                    if let Some(base) = child
                        .attribute("base")
                        .and_then(|b| self.declared("complexType", b))
                    {
                        self.fields(prefix, base, depth, nesting + 1);
                    }
                    self.fields(prefix, child, depth, nesting + 1);
                }
                _ => {}
            }
        }
    }
}

/// The sample envelope of an operation whose input message is `message`.
fn envelope(
    root: Element<'_, '_>,
    message: Option<Element<'_, '_>>,
    operation: &str,
    rpc: bool,
    soap12: bool,
) -> String {
    let namespace = root.attribute("targetNamespace").unwrap_or_default();
    let envelope = if soap12 {
        "http://www.w3.org/2003/05/soap-envelope"
    } else {
        "http://schemas.xmlsoap.org/soap/envelope/"
    };
    let mut types = Types {
        root,
        written: 0,
        out: String::new(),
    };
    let parts: Vec<_> = message
        .into_iter()
        .flat_map(|m| children(m, WSDL, "part"))
        .collect();
    if rpc {
        types
            .out
            .push_str(&format!("    <web:{}>\n", escape(operation)));
        for part in &parts {
            if let Some(name) = part.attribute("name") {
                types.named("", name, *part, 1);
            }
        }
        types
            .out
            .push_str(&format!("    </web:{}>\n", escape(operation)));
    } else {
        for part in &parts {
            let declared = part
                .attribute("element")
                .and_then(|e| types.declared("element", e));
            match declared {
                Some(element) => types.element("web:", element, 0),
                None => {
                    if let Some(name) = part.attribute("element").or(part.attribute("name")) {
                        types.named("web:", local(name), *part, 0);
                    }
                }
            }
        }
    }
    format!(
        "<soapenv:Envelope xmlns:soapenv=\"{envelope}\" xmlns:web=\"{}\">\n  \
         <soapenv:Header/>\n  <soapenv:Body>\n{}  </soapenv:Body>\n</soapenv:Envelope>",
        escape(namespace),
        types.out
    )
}

pub(super) fn import(text: &str) -> Result<Collection, String> {
    // A document type definition is refused by the parser, so no entity is
    // ever expanded.
    let xml = Xml::parse(text).map_err(|e| format!("the WSDL is not valid XML: {e}"))?;
    let root = xml.root_element();
    if !root.has_tag_name((WSDL, "definitions")) {
        return Err("this is not a WSDL 1.1 file".to_string());
    }
    let named = |tag: &'static str, name: &str| {
        children(root, WSDL, tag).find(|n| n.attribute("name") == Some(local(name)))
    };
    let mut folders = Vec::new();
    let mut warnings = Vec::new();
    let mut seen = Vec::new();
    for service in children(root, WSDL, "service") {
        for port in children(service, WSDL, "port") {
            let address = port.children().find_map(|c| {
                let soap = [SOAP11, SOAP12]
                    .into_iter()
                    .find(|ns| c.has_tag_name((*ns, "address")))?;
                Some((soap, c.attribute("location")?))
            });
            let Some((soap, location)) = address else {
                continue;
            };
            let Some(binding) = port.attribute("binding").and_then(|b| named("binding", b)) else {
                continue;
            };
            // SOAP 1.1 and 1.2 ports usually offer the same operations.
            let key = (binding.attribute("type"), soap);
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            let port_type = binding.attribute("type").and_then(|t| named("portType", t));
            let style = children(binding, soap_ns(soap), "binding")
                .next()
                .and_then(|b| b.attribute("style"));
            let soap12 = soap == SOAP12;
            let mut items = Vec::new();
            for operation in children(binding, WSDL, "operation") {
                let Some(name) = operation.attribute("name") else {
                    continue;
                };
                let detail = children(operation, soap_ns(soap), "operation").next();
                let action = detail
                    .and_then(|d| d.attribute("soapAction"))
                    .unwrap_or_default();
                let rpc = detail.and_then(|d| d.attribute("style")).or(style) == Some("rpc");
                let message = port_type
                    .and_then(|p| {
                        children(p, WSDL, "operation").find(|o| o.attribute("name") == Some(name))
                    })
                    .and_then(|o| children(o, WSDL, "input").next())
                    .and_then(|i| i.attribute("message"))
                    .and_then(|m| named("message", m));
                let mut doc = blank_request(name);
                draft::set_method(&mut doc, "POST");
                draft::set_url(&mut doc, location);
                let content_type = if soap12 {
                    format!("application/soap+xml; charset=utf-8; action=\"{action}\"")
                } else {
                    "text/xml; charset=utf-8".to_string()
                };
                let mut headers = vec![row("Content-Type", content_type, true)];
                if !soap12 {
                    headers.push(row("SOAPAction", format!("\"{action}\""), true));
                }
                draft::set_rows(&mut doc, "headers", &headers);
                draft::set_body_mode(&mut doc, "xml");
                draft::set_body(&mut doc, "xml", &envelope(root, message, name, rpc, soap12));
                items.push(Node::Request {
                    name: name.to_string(),
                    doc,
                });
            }
            if !items.is_empty() {
                folders.push(Node::Folder {
                    name: port.attribute("name").unwrap_or("SOAP").to_string(),
                    settings: blank(),
                    items,
                });
            }
        }
    }
    if folders.is_empty() {
        return Err("the WSDL has no SOAP operation".to_string());
    }
    if root
        .descendants()
        .any(|n| n.has_tag_name((XSD, "import")) && n.attribute("schemaLocation").is_some())
    {
        warnings.push("schemas in other files were not read".to_string());
    }
    let name = children(root, WSDL, "service")
        .next()
        .and_then(|s| s.attribute("name"))
        .or(root.attribute("name"))
        .unwrap_or("SOAP service")
        .to_string();
    Ok(Collection {
        name,
        settings: blank(),
        items: folders,
        environments: Vec::new(),
        warnings,
    })
}

fn soap_ns(found: &str) -> &'static str {
    if found == SOAP12 {
        SOAP12
    } else {
        SOAP11
    }
}
