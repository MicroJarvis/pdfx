use super::*;

fn label(text: &str) -> Option<(&'static str, &str, &str)> {
    let prefix = text.split_whitespace().next()?;
    let kind = match prefix.trim_end_matches('.').to_ascii_lowercase().as_str() {
        "fig" | "figure" | "图" => "Figure",
        "tab" | "table" | "表" => "Table",
        "eq" | "equation" => "Equation",
        _ => return None,
    };
    let rest = text[prefix.len()..].trim_start().trim_start_matches('(');
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .unwrap_or(rest.len());
    let number = rest[..end].trim_end_matches('.');
    if number.is_empty()
        || number.len() > 12
        || !(number.chars().any(|c| c.is_ascii_digit())
            || number.chars().all(|c| "IVXL".contains(c)))
    {
        return None;
    }
    Some((kind, number, &rest[number.len()..]))
}
// Compare candidates in the caption's reading direction, then return the
// visual rectangle. Long intervening prose and the column gutter stop growth.
fn artwork(
    c: &LineInfo,
    rows: &[LineInfo],
    features: &Features,
    below: bool,
    table: bool,
) -> Option<Bounds> {
    let [l, t, r, b] = c.local();
    let (left, right) = if r < 0.505 {
        (0., 0.505)
    } else if l > 0.495 {
        (0.495, 1.)
    } else {
        (0., 1.)
    };
    let distance = |a: Bounds| if below { a[1] - b } else { t - a[3] };
    let inside = |a: Bounds| {
        a[0] >= left - 0.01 && a[2] <= right + 0.01 && a[2] > l - 0.06 && a[0] < r + 0.06
    };
    let stop = rows
        .iter()
        .filter(|line| {
            line.turn == c.turn
                && !line.art
                && (line.text.len() > 42 || label(&line.text).is_some())
        })
        .map(LineInfo::local)
        .filter(|a| inside(*a))
        .map(distance)
        .filter(|d| *d > 0.006 && (!below || *d > 0.036))
        .fold(0.5, f64::min);
    let mut parts: Vec<_> = features
        .graphics
        .iter()
        .map(|a| local(*a, c.turn))
        .filter(|a| {
            let d = distance(*a);
            inside(*a)
                && d >= -0.003
                && d < stop
                && d + a[3] - a[1] < stop + 0.01
                && (if table { a[2] - a[0] > 0.1 } else { true })
        })
        .collect();
    parts.sort_by(|a, b| distance(*a).total_cmp(&distance(*b)));
    let mut extent = 0.;
    let mut bounds = None;
    for a in parts {
        if distance(a) > extent + 0.18 {
            break;
        }
        extent = extent.max(distance(a) + a[3] - a[1]);
        bounds = Some(bounds.map_or(a, |v| union(v, a)));
    }
    let mut rect = bounds?;
    if rect[2] - rect[0] < 0.07 || rect[3] - rect[1] < 0.013 {
        return None;
    }
    for line in rows
        .iter()
        .filter(|line| line.turn == c.turn && line.text.len() < 40)
    {
        let a = line.local();
        if inside(a) && distance(a) > 0. && a[1] >= rect[1] - 0.015 && a[3] <= rect[3] + 0.015 {
            rect = union(rect, a);
        }
    }
    Some(local(rect, (4 - c.turn) % 4))
}

fn choose_artwork(
    caption: &LineInfo,
    rows: &[LineInfo],
    features: &Features,
    table: bool,
) -> Option<Bounds> {
    let graphic = [true, false]
        .into_iter()
        .filter_map(|below| artwork(caption, rows, features, below, table))
        .max_by(|a, b| {
            let area = |r: &Bounds| (r[2] - r[0]).max(0.) * (r[3] - r[1]).max(0.);
            area(a).total_cmp(&area(b))
        })
        .map(|rect| {
            let caption_local = caption.local();
            let mut expanded = local(rect, caption.turn);
            let above = expanded[3] <= caption_local[1] + 0.02;
            let below = expanded[1] >= caption_local[3] - 0.02;
            for graphic in &features.graphics {
                let candidate = local(*graphic, caption.turn);
                let same_side = (above && candidate[3] <= caption_local[1] + 0.02)
                    || (below && candidate[1] >= caption_local[3] - 0.02);
                let same_column = candidate[0] < caption_local[2] + 0.08
                    && candidate[2] > caption_local[0] - 0.08;
                let distance = if above {
                    caption_local[1] - candidate[3]
                } else {
                    candidate[1] - caption_local[3]
                };
                if same_side && same_column && (0.0..0.34).contains(&distance) {
                    expanded = union(expanded, candidate);
                }
            }
            if !table && expanded[3] - expanded[1] < 0.15 && above {
                let gap = caption_local[1] - expanded[3];
                if (0.02..0.22).contains(&gap) {
                    expanded[3] = (caption_local[1] - 0.015).max(expanded[3]);
                }
            } else if !table && expanded[3] - expanded[1] < 0.15 && below {
                let gap = expanded[1] - caption_local[3];
                if (0.02..0.22).contains(&gap) {
                    expanded[1] = (caption_local[3] + 0.015).min(expanded[1]);
                }
            }
            local(expanded, (4 - caption.turn) % 4)
        });
    graphic.or_else(|| table_text_artwork(caption, rows))
}

fn table_text_artwork(caption: &LineInfo, rows: &[LineInfo]) -> Option<Bounds> {
    let [left, top, right, bottom] = caption.local();
    let (column_left, column_right) = if right < 0.505 {
        (0., 0.505)
    } else if left > 0.495 {
        (0.495, 1.)
    } else {
        (0., 1.)
    };
    let mut candidates = rows
        .iter()
        .filter(|line| line.turn == caption.turn && !line.art && line.text.len() <= 96)
        .map(|line| (line, line.local()))
        .filter(|(_, rect)| {
            rect[0] >= column_left - 0.01
                && rect[2] <= column_right + 0.01
                && rect[2] > left - 0.06
                && rect[0] < right + 0.06
        })
        .filter(|(_, rect)| {
            let below = rect[1] - bottom;
            let above = top - rect[3];
            (0.004..0.34).contains(&below) || (0.004..0.34).contains(&above)
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|a, b| {
        let da = (a.1[1] - bottom).abs().min((top - a.1[3]).abs());
        let db = (b.1[1] - bottom).abs().min((top - b.1[3]).abs());
        da.total_cmp(&db)
    });
    let first = candidates.first()?.1;
    let mut rect = first;
    let mut used = 1;
    let mut last = first;
    for (_, next) in candidates.into_iter().skip(1) {
        let gap = (next[1] - last[3]).abs().min((last[1] - next[3]).abs());
        if gap > 0.055 {
            continue;
        }
        rect = union(rect, next);
        last = next;
        used += 1;
    }
    (used >= 3 && rect[2] - rect[0] > 0.2 && rect[3] - rect[1] > 0.04).then_some(rect)
}
fn equation(l: &LineInfo, rows: &[LineInfo]) -> Option<(String, Bounds)> {
    let (expr, number) = l.text.strip_suffix(')')?.rsplit_once('(')?;
    if number.len() > 8
        || !number.starts_with(|c: char| c.is_ascii_digit())
        || !number
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.')
        || expr
            .split_whitespace()
            .any(|w| w.len() > 12 && w.chars().all(char::is_alphabetic))
    {
        return None;
    }
    let [x, y, right, b] = l.local();
    if right < 0.35 || l.art {
        return None;
    }
    let mut math = false;
    let mut rect = l.bbox;
    for line in rows.iter().filter(|row| row.turn == l.turn && !row.art) {
        let a = line.local();
        if a[1] > b + 0.006
            || a[3] < y - 0.006
            || a[0] > right
            || (x >= 0.5
                && a[2] < 0.49
                && rows.iter().any(|r| r.local()[2] < 0.5 && r.text.len() > 35))
        {
            continue;
        }
        if line.text.chars().any(|c| "=∑∫√≤≥±×≈∂∏∞∇^_→".contains(c)) || line.math
        {
            math = true;
        }
        if line.text.len() <= 150 {
            rect = union(rect, line.bbox);
        }
    }
    let mut visible = local(rect, l.turn);
    if visible[2] - visible[0] < 0.30 {
        visible[0] = (visible[0] - 0.22).max(0.);
        visible[1] = (visible[1] - 0.01).max(0.);
        visible[2] = (visible[2] + 0.01).min(1.);
        visible[3] = (visible[3] + 0.01).min(1.);
    }
    math.then(|| (number.to_owned(), local(visible, (4 - l.turn) % 4)))
}
pub(super) fn detect(rows: &[LineInfo], features: &Features, entities: &mut Vec<Entity>) {
    for (i, l) in rows.iter().enumerate() {
        if entities.len() >= MAX_ENTITIES {
            break;
        }
        let mut caption_bbox = l.bbox;
        let (kind, label, number, caption, bbox, confidence) = if let Some((name, number, rest)) =
            label(&l.text)
            && name != "Equation"
            && rest.starts_with([':', '.', '：', '|'])
        {
            let table = name == "Table";
            let visual = choose_artwork(l, rows, features, table);
            let mut caption = rest
                .trim_start_matches([':', '.', '：', '|', ' '])
                .to_owned();
            let mut prev = l.local();
            for next in rows.iter().skip(i + 1).take(5) {
                let a = next.local();
                if caption.ends_with('.')
                    || next.turn != l.turn
                    || (prev[0] - a[0]).abs() > 0.04
                    || !(0.0..0.012).contains(&(a[1] - prev[3]))
                    || (next.em - l.em).abs() > 1.
                    || next.art
                    || label(&next.text).is_some()
                {
                    break;
                }
                caption.push(' ');
                caption.push_str(&next.text);
                caption_bbox = union(caption_bbox, next.bbox);
                prev = a;
            }
            (
                if table {
                    EntityKind::Table
                } else {
                    EntityKind::Figure
                },
                name,
                number.to_owned(),
                caption,
                visual.unwrap_or(l.bbox),
                if visual.is_some() { 0.92 } else { 0.6 },
            )
        } else if let Some((number, bbox)) = equation(l, rows) {
            (
                EntityKind::Equation,
                "Equation",
                number,
                l.text.clone(),
                bbox,
                0.9,
            )
        } else {
            continue;
        };
        let id = format!(
            "{}-{}",
            label.to_lowercase(),
            number.to_lowercase().replace('.', "-")
        );
        let duplicate = entities
            .iter()
            .position(|e| e.kind == kind && e.number == number && e.page_index == l.page_index);
        if let Some(existing) = duplicate {
            entities[existing].bbox = union(entities[existing].bbox, bbox);
            entities[existing].caption_bbox = union(entities[existing].caption_bbox, caption_bbox);
            entities[existing].confidence = entities[existing].confidence.max(confidence);
            continue;
        }
        // A continued table has its own location. Keep the first ID stable,
        // and do not let later selections silently resolve to its first page.
        let id = if entities.iter().any(|e| e.id == id) {
            format!("{id}-p{}", l.page_index + 1)
        } else {
            id
        };
        entities.push(Entity {
            id,
            kind,
            label: label.into(),
            number,
            caption: caption.chars().take(1024).collect(),
            page_index: l.page_index,
            bbox,
            caption_bbox,
            mentions: vec![],
            confidence,
        });
    }
}
pub(super) fn bind(entities: &mut [Entity], lines: &[LineInfo]) {
    let mut ids = BTreeMap::new();
    for (i, e) in entities.iter().enumerate() {
        ids.entry((e.label.clone(), e.number.clone()))
            .and_modify(|v| *v = None)
            .or_insert(Some(i));
    }
    for l in lines {
        for (start, _) in l
            .text
            .match_indices(['F', 'f', 'T', 't', 'E', 'e', '图', '表'])
        {
            if l.text[..start].ends_with(char::is_alphanumeric) {
                continue;
            }
            if let Some((name, num, _)) = label(&l.text[start..])
                && let Some(&Some(i)) = ids.get(&(name.to_string(), num.to_string()))
            {
                let e = &mut entities[i];
                if e.confidence >= CONFIRMED
                    && e.mentions.len() < 256
                    && !(l.page_index == e.page_index && overlap(l.bbox, e.caption_bbox))
                {
                    e.mentions.push(l.id());
                }
            }
        }
    }
}
