//! bounded SVG parsing shared by worker-owned icon and background decoding

use resvg::usvg;

pub(crate) fn parse(data: &[u8]) -> Option<usvg::Tree> {
    let text = std::str::from_utf8(data).ok()?;
    let xml = roxmltree::Document::parse(text).ok()?;
    let mut elements = 0;
    for node in xml.descendants().filter(roxmltree::Node::is_element) {
        elements += 1;
        if elements > 1024
            || node.ancestors().count() > 32
            || matches!(
                node.tag_name().name(),
                "image" | "text" | "feConvolveMatrix" | "feTurbulence"
            )
        {
            return None;
        }
    }
    let mut pending = vec![(xml.root_element(), 0)];
    let mut expanded = 0;
    while let Some((node, depth)) = pending.pop() {
        expanded += 1;
        if expanded > 2048 || depth > 32 {
            return None;
        }
        if node.tag_name().name() == "use" {
            let reference = node
                .attributes()
                .find(|attribute| attribute.name() == "href")?
                .value()
                .strip_prefix('#')?;
            let target = xml
                .descendants()
                .find(|candidate| candidate.attribute("id") == Some(reference))?;
            pending.push((target, depth + 1));
        }
        pending.extend(
            node.children()
                .filter(roxmltree::Node::is_element)
                .map(|child| (child, depth + 1)),
        );
    }
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(text, &options).ok()?;
    if tree.size().width() > 4096.0 || tree.size().height() > 4096.0 {
        return None;
    }
    Some(tree)
}
