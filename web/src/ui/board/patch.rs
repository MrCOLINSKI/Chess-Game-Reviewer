//! Redraws a board in place: only the squares, pieces and marks that changed are touched.
//! Replacing the whole drawing on every press, pick-up and drop made the pieces flash.
use web_sys::Element;

fn children(of: &Element) -> Vec<Element> {
    std::iter::successors(of.first_element_child(), Element::next_element_sibling).collect()
}

/// Whether what is drawn already shows `new`. A piece still gliding to its square counts as
/// the piece standing there, so the glide finishes whatever is pressed meanwhile.
fn shows(old: &Element, old_html: &str, new_html: &str) -> bool {
    old_html == new_html || (old.class_list().contains("slide") && old.inner_html() == new_html)
}

/// Makes `face` show the drawing in `html` (one SVG element).
pub fn redraw(face: &Element, html: &str) {
    let fresh = face
        .owner_document()
        .and_then(|d| d.create_element("div").ok());
    let (Some(old), Some(fresh)) = (face.first_element_child(), fresh) else {
        face.set_inner_html(html);
        return;
    };
    fresh.set_inner_html(html);
    let Some(new) = fresh.first_element_child() else {
        face.set_inner_html(html);
        return;
    };
    // Both are drawn in the same order, so one pass finds what stayed.
    let svg = old;
    let old: Vec<(Element, String)> = children(&svg)
        .into_iter()
        .map(|e| {
            let h = e.outer_html();
            (e, h)
        })
        .collect();
    let mut at = 0;
    for n in children(&new) {
        let h = n.outer_html();
        if let Some(skip) = old[at..].iter().position(|(e, o)| shows(e, o, &h)) {
            for (gone, _) in &old[at..at + skip] {
                gone.remove();
            }
            at += skip + 1;
        } else {
            let _ = svg.insert_before(&n, old.get(at).map(|(e, _)| e.as_ref()));
        }
    }
    for (gone, _) in &old[at..] {
        gone.remove();
    }
}
