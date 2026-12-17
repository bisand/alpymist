//! Laying out and painting the popups.
//!
//! The processor and memory, top to bottom: the processor — its icon, name,
//! clock and temperature, how busy it is — a graph of the last two minutes,
//! and a bar for each core; memory the same way, with a bar split into used
//! and cache; the busiest processes, sorted either way; what the bar shows;
//! and a footer of keys.
//!
//! The network: the traffic now and a graph of it, a card for each link with
//! its addresses, a card for the routes and name servers, what the bar shows,
//! and the footer.
//!
//! The same [`Layout`] answers where a click landed.

// Painting is rectangles and pens: r, m, u, x, y and w are what they are.
#![allow(clippy::many_single_char_names, clippy::similar_names)]

use crate::history::{History, LENGTH};
use crate::network::{self, Link};
use crate::popup::{Focus, Page, Popup, Show, Sort, Target};
use crate::{bar, kernel};
use alpymist_widget::Appearance;
use alpymist_widget::draw::{self, Ink, Metrics, Segment, Styles};
use denise::geom::{Point, Rect, Size};
use denise::painter::Pen;
use denise::{Color, Frame};
use denise_render::Canvas;

pub use alpymist_widget::draw::Fonts;

/// Popup width in logical pixels, at a 16 px font.
const WIDTH: i32 = 420;

/// Where everything goes, in physical pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The sizes everything is measured in.
    pub metrics: Metrics,
    /// The whole panel.
    pub size: Size,
    /// The processor's, or the network's, icon, title and figure.
    pub header: Rect,
    /// The processor's, or the traffic's, graph.
    pub graph: Rect,
    /// A bar for each core.
    pub cores: Option<Rect>,
    /// Memory's icon, title and figure.
    pub memory_header: Option<Rect>,
    /// Memory used and cache.
    pub memory_bar: Option<Rect>,
    /// Memory's graph.
    pub memory_graph: Option<Rect>,
    /// "Processes", and the sort beside it.
    pub processes_heading: Option<Rect>,
    /// Each sort's segment.
    pub sorts: Vec<(Sort, Rect)>,
    /// Each process's row.
    pub rows: Vec<Rect>,
    /// A card for each link, then the routes'.
    pub cards: Vec<Rect>,
    /// The "Show in the bar" heading.
    pub shows_heading: Rect,
    /// Each box.
    pub shows: Vec<(Show, Rect)>,
    /// Why saving failed.
    pub error: Option<Rect>,
    /// The footer.
    pub footer: Rect,
}

/// The routes card's lines.
#[must_use]
pub fn routes(state: &network::State) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for g in [&state.gateway, &state.gateway6].into_iter().flatten() {
        let via = g.via.map_or_else(|| "direct".to_owned(), |v| v.to_string());
        let label = if out.is_empty() { "Gateway" } else { "" };
        out.push((label, format!("{via} on {}", g.interface)));
    }
    for (i, server) in state.dns.iter().take(3).enumerate() {
        out.push((if i == 0 { "DNS" } else { "" }, server.clone()));
    }
    if out.is_empty() {
        out.push(("Gateway", "none".to_owned()));
    }
    out
}

impl Layout {
    /// Lay out `popup` at an output scale.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn new(appearance: &Appearance, popup: &Popup, scale: u32) -> Self {
        let m = Metrics::new(appearance, scale, WIDTH);
        let u = m.unit;
        let x = m.inner_x();
        let w = m.inner_w();
        let row_h = u * 5 / 4;
        let header = Rect::new(x, m.border + m.pad / 2, w, u * 3);
        let graph = Rect::new(x, header.bottom() + m.px(4), w, u * 3);
        let mut y = graph.bottom();
        let (mut cores, mut memory_header, mut memory_bar, mut memory_graph) =
            (None, None, None, None);
        let (mut processes_heading, mut sorts, mut rows, mut cards) =
            (None, Vec::new(), Vec::new(), Vec::new());

        match popup.page() {
            Page::System => {
                if popup.system_state().cores.len() > 1 {
                    let r = Rect::new(x, y + m.px(6), w, u * 3 / 2);
                    cores = Some(r);
                    y = r.bottom();
                }
                let h = Rect::new(x, y + m.px(8), w, u * 3);
                memory_header = Some(h);
                let bar = Rect::new(x, h.bottom() + m.px(4), w, m.px(6));
                memory_bar = Some(bar);
                let g = Rect::new(x, bar.bottom() + m.px(4) + row_h, w, u * 2);
                memory_graph = Some(g);
                let heading = Rect::new(x, g.bottom() + m.px(8), w, u * 2);
                processes_heading = Some(heading);
                let track_w = w * 11 / 20;
                let track = Rect::new(
                    heading.right() - track_w,
                    heading.y + (heading.height - u * 3 / 2) / 2,
                    track_w,
                    u * 3 / 2,
                );
                sorts = Sort::ALL
                    .into_iter()
                    .zip(draw::segments(track, Sort::ALL.len(), m.px(2)))
                    .collect();
                y = heading.bottom() + m.px(2);
                for _ in 0..crate::popup::ROWS {
                    rows.push(Rect::new(x, y, w, row_h));
                    y += row_h;
                }
            }
            Page::Network => {
                let state = popup.network_state();
                let lines = state
                    .links
                    .iter()
                    .map(|l| 1 + l.addresses.len())
                    .chain(std::iter::once(routes(state).len()));
                for n in lines {
                    let n = i32::try_from(n).unwrap_or(1);
                    let r = Rect::new(x, y + m.px(8), w, n * row_h + m.pad);
                    y = r.bottom();
                    cards.push(r);
                }
            }
        }

        let shows_heading = Rect::new(x, y + m.px(6), w, u * 2);
        y = shows_heading.bottom();
        let list_x = m.border + m.pad / 2;
        let col_w = (m.width - 2 * m.border - m.pad) / 2;
        let shows: Vec<(Show, Rect)> = Show::on(popup.page())
            .iter()
            .enumerate()
            .map(|(i, show)| {
                let column = i32::try_from(i % 2).unwrap_or(0);
                let row = i32::try_from(i / 2).unwrap_or(0);
                let r = Rect::new(
                    list_x + column * col_w,
                    y + row * u * 2,
                    col_w - m.px(4),
                    u * 2,
                );
                (*show, r)
            })
            .collect();
        y = shows.last().map_or(y, |(_, r)| r.bottom());
        let error = popup.error().map(|_| {
            let r = Rect::new(x, y + m.px(4), w, u * 7 / 4);
            y = r.bottom();
            r
        });
        let footer = Rect::new(x, y + m.px(4), w, u * 7 / 4);
        Self {
            metrics: m,
            size: m.size(footer.bottom()),
            header,
            graph,
            cores,
            memory_header,
            memory_bar,
            memory_graph,
            processes_heading,
            sorts,
            rows,
            cards,
            shows_heading,
            shows,
            error,
            footer,
        }
    }

    /// What is under `point`.
    #[must_use]
    pub fn hit(&self, point: Point) -> Option<Target> {
        if let Some((s, _)) = self.sorts.iter().find(|(_, r)| r.contains(point)) {
            return Some(Target::Sort(*s));
        }
        self.shows
            .iter()
            .find(|(_, r)| r.contains(point))
            .map(|(s, _)| Target::Show(*s))
    }

    fn sort_track(&self) -> Option<Rect> {
        let (first, last) = (self.sorts.first()?.1, self.sorts.last()?.1);
        Some(Rect::new(
            first.x,
            first.y,
            last.right() - first.x,
            first.height,
        ))
    }
}

/// `c` at `alpha` of 255.
fn faded(c: Color, alpha: u8) -> Color {
    Color::rgba(c.r, c.g, c.b, alpha)
}

/// A graph of up to [`LENGTH`] samples, newest at the right: `filled` as an
/// area, and `line`, if any, as a line over it, both against `top`.
fn graph(
    pen: &mut Pen<'_>,
    r: Rect,
    m: &Metrics,
    ink: &Ink,
    filled: (&History, bool, Color),
    line: Option<Color>,
    top: f64,
) {
    draw::card(pen, r, m, ink);
    let (history, first, fill) = filled;
    let inner = Rect::new(
        r.x + m.px(4),
        r.y + m.px(4),
        r.width - m.px(8),
        r.height - m.px(8),
    );
    let series = |first: bool| {
        if first {
            &history.first
        } else {
            &history.second
        }
    };
    let top = if top > 0.0 { top } else { 1.0 };
    let step = f64::from(inner.width) / f64::from(i32::try_from(LENGTH - 1).unwrap_or(1));
    let point = |i: usize, n: usize, v: f64| {
        let from_right = i32::try_from(n - 1 - i).unwrap_or(0);
        #[allow(clippy::cast_possible_truncation)]
        let px = inner.right() - (f64::from(from_right) * step).round() as i32;
        #[allow(clippy::cast_possible_truncation)]
        let py =
            inner.bottom() - ((v / top).clamp(0.0, 1.0) * f64::from(inner.height)).round() as i32;
        Point::new(px, py)
    };
    let mut clip = pen.with_clip(inner);
    let values = series(first);
    let n = values.len();
    let mut columns = Vec::new();
    for (i, v) in values.iter().enumerate() {
        let p = point(i, n, *v);
        #[allow(clippy::cast_possible_truncation)]
        let w = (step.ceil() as i32).max(1);
        columns.push(Rect::new(p.x - w, p.y, w, inner.bottom() - p.y));
    }
    clip.fill_rects(&columns, faded(fill, 0x70));
    for (i, pair) in values.iter().collect::<Vec<_>>().windows(2).enumerate() {
        clip.draw_line(point(i, n, *pair[0]), point(i + 1, n, *pair[1]), fill);
    }
    if let Some(colour) = line {
        let values = series(!first);
        let n = values.len();
        for (i, pair) in values.iter().collect::<Vec<_>>().windows(2).enumerate() {
            clip.draw_line(point(i, n, *pair[0]), point(i + 1, n, *pair[1]), colour);
        }
    }
}

/// An icon, a title over a subtitle, and a figure on the right.
#[allow(clippy::too_many_arguments)]
fn header(
    pen: &mut Pen<'_>,
    fonts: &mut Fonts,
    st: &Styles,
    m: &Metrics,
    ink: &Ink,
    h: Rect,
    (icon, icon_ink): (&str, Color),
    (title, subtitle): (&str, &str),
    (figure, reserve): (&str, i32),
) {
    let u = m.unit;
    let icon_box = Rect::new(h.x - m.px(4), h.y, u * 2, h.height);
    draw::centred(
        pen,
        &mut fonts.engine,
        st.icon_large,
        icon_box,
        icon,
        icon_ink,
    );
    let tx = icon_box.right() + u / 2;
    let figure_x = if figure.is_empty() {
        h.right()
    } else {
        draw::right_label(pen, &mut fonts.engine, st.large, h, figure, ink.text)
    };
    let text_w = (figure_x.min(h.right() - reserve) - tx - u / 2).max(0);
    let line_h = h.height / 2;
    draw::label(
        pen,
        &mut fonts.engine,
        st.strong,
        Rect::new(tx, h.y + m.px(2), text_w, line_h),
        title,
        ink.text,
    );
    draw::label(
        pen,
        &mut fonts.engine,
        st.small,
        Rect::new(tx, h.y + line_h - m.px(2), text_w, line_h),
        subtitle,
        ink.dim,
    );
}

/// A dim label and a value beside it, at `label_w`.
#[allow(clippy::too_many_arguments)]
fn pair(
    pen: &mut Pen<'_>,
    fonts: &mut Fonts,
    st: &Styles,
    ink: &Ink,
    r: Rect,
    label_w: i32,
    label: &str,
    value: &str,
) {
    draw::label(pen, &mut fonts.engine, st.small, r, label, ink.dim);
    let v = Rect::new(r.x + label_w, r.y, (r.width - label_w).max(0), r.height);
    draw::label(pen, &mut fonts.engine, st.small, v, value, ink.text);
}

/// Paint the whole popup.
pub fn paint(
    frame: &mut Frame<'_>,
    layout: &Layout,
    appearance: &Appearance,
    fonts: &mut Fonts,
    popup: &Popup,
) {
    let mut canvas = Canvas::new(frame);
    let mut pen = canvas.pen();
    let m = &layout.metrics;
    let ink = Ink::new(appearance);
    let st = fonts.styles(m);
    draw::panel(&mut pen, layout.size, m, &ink);
    match popup.page() {
        Page::System => paint_system(&mut pen, layout, fonts, &st, &ink, popup),
        Page::Network => paint_network(&mut pen, layout, fonts, &st, &ink, popup),
    }

    draw::label(
        &mut pen,
        &mut fonts.engine,
        st.small,
        layout.shows_heading,
        "Show in the bar",
        ink.dim,
    );
    let hover = popup.hover();
    for (show, r) in &layout.shows {
        draw::check(
            &mut pen,
            fonts,
            &st,
            *r,
            show.label(),
            popup.shown(*show),
            hover == Some(Target::Show(*show)),
            m,
            &ink,
        );
    }
    if let (Some(r), Some(e)) = (layout.error, popup.error()) {
        draw::label(&mut pen, &mut fonts.engine, st.small, r, e, ink.warn);
    }
    if popup.focus_visible() {
        let ring = match popup.focus() {
            Focus::Sort => layout.sort_track().map(|r| (r, m.px(8))),
            Focus::Show(s) => layout
                .shows
                .iter()
                .find(|(t, _)| *t == s)
                .map(|(_, r)| (*r, m.px(6))),
        };
        if let Some((r, radius)) = ring {
            draw::focus_ring(&mut pen, r, radius, m, &ink);
        }
    }
    let hints = match popup.focus() {
        Focus::Sort if popup.focus_visible() => "←→ sort    tab move    esc close",
        Focus::Show(_) if popup.focus_visible() => "space tick    tab move    esc close",
        _ => "tab move    space tick    esc close",
    };
    draw::hints(
        &mut pen,
        &mut fonts.engine,
        st.small,
        layout.footer,
        hints,
        &ink,
    );
}

#[allow(clippy::too_many_lines)]
fn paint_system(
    pen: &mut Pen<'_>,
    layout: &Layout,
    fonts: &mut Fonts,
    st: &Styles,
    ink: &Ink,
    popup: &Popup,
) {
    let m = &layout.metrics;
    let u = m.unit;
    let s = popup.system_state();
    let busy = s.cpu.is_some_and(|c| c >= bar::WARNING);
    // The clock and the heat first: a long model name is what gets cut.
    let mut about = vec![];
    if let Some(mhz) = s.mhz {
        about.push(format!("{:.2} GHz", f64::from(mhz) / 1000.0));
    }
    if let Some(t) = s.temperature {
        about.push(format!("{t:.0} °C"));
    }
    if !popup.model().is_empty() {
        about.push(popup.model().to_owned());
    }
    if s.cores.len() > 1 {
        about.push(format!("{} cores", s.cores.len()));
    }
    let figure = s.cpu.map(bar::percent).unwrap_or_default();
    header(
        pen,
        fonts,
        st,
        m,
        ink,
        layout.header,
        (bar::CPU, if busy { ink.warn } else { ink.accent }),
        ("Processor", &about.join(" · ")),
        (&figure, 0),
    );
    graph(
        pen,
        layout.graph,
        m,
        ink,
        (&s.history, true, ink.accent),
        None,
        1.0,
    );

    if let Some(r) = layout.cores {
        let n = i32::try_from(s.cores.len()).unwrap_or(1).max(1);
        let gap = if n > 16 { m.px(1) } else { m.px(3) };
        let w = ((r.width - gap * (n - 1)) / n).max(1);
        for (i, load) in s.cores.iter().enumerate() {
            let i = i32::try_from(i).unwrap_or(0);
            let column = Rect::new(r.x + i * (w + gap), r.y, w, r.height);
            pen.fill_rounded_rect(column, m.px(2), ink.card);
            #[allow(clippy::cast_possible_truncation)]
            let h = (f64::from(*load) * f64::from(r.height)).round() as i32;
            if h > 0 {
                let fill = if *load >= bar::WARNING {
                    ink.warn
                } else {
                    ink.accent
                };
                pen.fill_rounded_rect(
                    Rect::new(column.x, column.bottom() - h, w, h),
                    m.px(2),
                    fill,
                );
            }
        }
    }

    let mem = &s.memory;
    if let Some(h) = layout.memory_header {
        let full = mem.fraction() >= bar::WARNING;
        let mut about = format!("{} of {}", bar::bytes(mem.used()), bar::bytes(mem.total));
        if mem.swap_total > 0 {
            about.push_str(" · swap ");
            about.push_str(&bar::bytes(mem.swap_used()));
        }
        let figure = if mem.total > 0 {
            bar::percent(mem.fraction())
        } else {
            String::new()
        };
        header(
            pen,
            fonts,
            st,
            m,
            ink,
            h,
            (bar::MEMORY, if full { ink.warn } else { ink.accent }),
            ("Memory", &about),
            (&figure, 0),
        );
    }
    if let Some(r) = layout.memory_bar {
        // Used, then cache after it, on the free track.
        let cached = f64::from(kernel::fraction(mem.used() + mem.cache, mem.total));
        draw::meter(pen, r, cached, faded(ink.accent, 0x60), ink.selection);
        let used = f64::from(kernel::fraction(mem.used(), mem.total));
        if used > 0.0 {
            draw::meter(pen, r, used, ink.accent, Color::rgba(0, 0, 0, 0));
        }
        let legend = Rect::new(r.x, r.bottom() + m.px(2), r.width, u * 5 / 4);
        let text = format!(
            "Used {} · Cache {} · Free {}",
            bar::bytes(mem.used()),
            bar::bytes(mem.cache),
            bar::bytes(mem.free())
        );
        draw::label(pen, &mut fonts.engine, st.small, legend, &text, ink.dim);
    }
    if let Some(r) = layout.memory_graph {
        graph(pen, r, m, ink, (&s.history, false, ink.accent), None, 1.0);
    }

    if let Some(h) = layout.processes_heading {
        draw::label(pen, &mut fonts.engine, st.small, h, "Processes", ink.dim);
    }
    let parts: Vec<Segment<'_>> = layout
        .sorts
        .iter()
        .map(|(sort, _)| Segment {
            icon: "",
            label: sort.label(),
            chosen: popup.sort() == *sort,
            hovered: popup.hover() == Some(Target::Sort(*sort)),
            enabled: true,
        })
        .collect();
    let rects: Vec<Rect> = layout.sorts.iter().map(|(_, r)| *r).collect();
    draw::segmented(pen, fonts, st, &rects, &parts, m, ink);

    let rows = popup.rows();
    let memory_w = u * 4;
    let cpu_w = u * 3;
    for (r, row) in layout.rows.iter().zip(&rows) {
        let mem_r = Rect::new(r.right() - memory_w, r.y, memory_w, r.height);
        let cpu_r = Rect::new(mem_r.x - cpu_w, r.y, cpu_w, r.height);
        let name_r = Rect::new(r.x, r.y, (cpu_r.x - r.x - u / 2).max(0), r.height);
        draw::label(
            pen,
            &mut fonts.engine,
            st.small,
            name_r,
            &row.name,
            ink.text,
        );
        let (cpu_ink, mem_ink) = match popup.sort() {
            Sort::Processor => (ink.text, ink.dim),
            Sort::Memory => (ink.dim, ink.text),
        };
        let cpu = format!("{:.1}%", row.cpu * 100.0);
        draw::right_label(pen, &mut fonts.engine, st.small, cpu_r, &cpu, cpu_ink);
        draw::right_label(
            pen,
            &mut fonts.engine,
            st.small,
            mem_r,
            &bar::bytes(row.memory),
            mem_ink,
        );
    }
    if rows.is_empty()
        && let Some(r) = layout.rows.first()
    {
        let text = if popup.loaded() {
            "Counting…"
        } else {
            "Reading…"
        };
        draw::label(pen, &mut fonts.engine, st.small, *r, text, ink.dim);
    }
}

fn paint_network(
    pen: &mut Pen<'_>,
    layout: &Layout,
    fonts: &mut Fonts,
    st: &Styles,
    ink: &Ink,
    popup: &Popup,
) {
    let m = &layout.metrics;
    let u = m.unit;
    let s = popup.network_state();
    let first = s.links.first();
    let subtitle = match first {
        Some(l) => format!("{} · {}", l.interface.kind.label(), l.interface.name),
        None if popup.loaded() => "Not connected".to_owned(),
        None => "Reading…".to_owned(),
    };
    let icon = if s.wired() {
        bar::ETHERNET
    } else {
        bar::NETWORK
    };
    let peak = s
        .history
        .first
        .iter()
        .chain(&s.history.second)
        .fold(0.0_f64, |a, b| a.max(*b))
        .max(10_000.0);
    let peak_text = format!("peak {}", network::rate(peak));
    let reserve = fonts.engine.measure_line(st.small, &peak_text) + u / 2;
    header(
        pen,
        fonts,
        st,
        m,
        ink,
        layout.header,
        (icon, if s.connected() { ink.accent } else { ink.dim }),
        ("Network", &subtitle),
        ("", reserve),
    );
    // The rates over the peak, on the right, in the graph's colours: they
    // are its legend.
    let h = layout.header;
    let line_h = h.height / 2;
    let top = Rect::new(h.x, h.y + m.px(2), h.width, line_h);
    if let Some((down, up)) = s.rates {
        let x = draw::right_label(
            pen,
            &mut fonts.engine,
            st.text,
            top,
            &format!("↑ {}", network::rate(up)),
            ink.warn,
        );
        let left = Rect::new(top.x, top.y, x - u - top.x, top.height);
        draw::right_label(
            pen,
            &mut fonts.engine,
            st.text,
            left,
            &format!("↓ {}", network::rate(down)),
            ink.accent,
        );
    }
    let bottom = Rect::new(h.x, h.y + line_h - m.px(2), h.width, line_h);
    draw::right_label(
        pen,
        &mut fonts.engine,
        st.small,
        bottom,
        &peak_text,
        ink.dim,
    );
    graph(
        pen,
        layout.graph,
        m,
        ink,
        (&s.history, true, ink.accent),
        Some(ink.warn),
        peak,
    );

    let row_h = u * 5 / 4;
    let label_w = fonts.engine.measure_line(st.small, "Gateway") + u / 2;
    let mut cards = layout.cards.iter();
    for (link, r) in s.links.iter().zip(&mut cards) {
        paint_link(pen, fonts, st, m, ink, (*r, row_h, label_w), link);
    }
    if let Some(r) = cards.next() {
        draw::card(pen, *r, m, ink);
        let mut y = r.y + m.pad / 2;
        for (label, value) in routes(s) {
            let line = Rect::new(r.x + m.pad / 2, y, r.width - m.pad, row_h);
            pair(pen, fonts, st, ink, line, label_w, label, &value);
            y += row_h;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_link(
    pen: &mut Pen<'_>,
    fonts: &mut Fonts,
    st: &Styles,
    m: &Metrics,
    ink: &Ink,
    (r, row_h, label_w): (Rect, i32, i32),
    link: &Link,
) {
    draw::card(pen, r, m, ink);
    let x = r.x + m.pad / 2;
    let w = r.width - m.pad;
    let mut y = r.y + m.pad / 2;
    let title = Rect::new(x, y, w, row_h);
    let name_w = draw::label(
        pen,
        &mut fonts.engine,
        st.strong,
        title,
        &link.interface.name,
        ink.text,
    );
    let rest = Rect::new(
        x + name_w + m.unit / 2,
        y,
        (w - name_w - m.unit / 2).max(0),
        row_h,
    );
    draw::right_label(
        pen,
        &mut fonts.engine,
        st.small,
        rest,
        &link.describe(),
        ink.dim,
    );
    y += row_h;
    for a in &link.addresses {
        let label = if a.contains(':') { "IPv6" } else { "IPv4" };
        pair(
            pen,
            fonts,
            st,
            ink,
            Rect::new(x, y, w, row_h),
            label_w,
            label,
            a,
        );
        y += row_h;
    }
}

#[cfg(test)]
mod tests {
    use super::Layout;
    use crate::config::Config;
    use crate::history::History;
    use crate::popup::{Page, Popup, Show, Sort, Target};
    use crate::{network, system};
    use alpymist_widget::Appearance;
    use denise::geom::{Point, Rect};

    fn centre(r: Rect) -> Point {
        Point::new(r.x + r.width / 2, r.y + r.height / 2)
    }

    fn popups() -> [Popup; 2] {
        let mut s = Popup::new(
            Page::System,
            Config::default(),
            History::default(),
            "Atom".into(),
        );
        let (a, b) = system::tests::two();
        s.system(a);
        s.system(b);
        let mut n = Popup::new(
            Page::Network,
            Config::default(),
            History::default(),
            String::new(),
        );
        let (a, b) = network::tests::two();
        n.network(a);
        n.network(b);
        [s, n]
    }

    #[test]
    fn everything_is_hit_where_it_is_drawn() {
        let [s, n] = popups();
        let l = Layout::new(&Appearance::default(), &s, 1);
        for (sort, r) in &l.sorts {
            assert_eq!(l.hit(centre(*r)), Some(Target::Sort(*sort)));
        }
        assert_eq!(l.sorts.len(), Sort::ALL.len());
        for (show, r) in &l.shows {
            assert_eq!(l.hit(centre(*r)), Some(Target::Show(*show)));
        }
        assert_eq!(l.hit(centre(l.graph)), None);
        assert!(l.cores.is_some());
        let l = Layout::new(&Appearance::default(), &n, 1);
        assert_eq!(l.shows.len(), Show::on(Page::Network).len());
        assert_eq!(l.cards.len(), 3, "two links and the routes");
    }

    #[test]
    fn the_layouts_scale_and_fit() {
        let a = Appearance::default();
        for p in popups() {
            let one = Layout::new(&a, &p, 1);
            let two = Layout::new(&a, &p, 2);
            assert_eq!(two.size.width, one.size.width * 2);
            assert_eq!(two.size.height, one.size.height * 2);
            assert!(one.footer.bottom() <= i32::try_from(one.size.height).unwrap());
            // The smallest screen Alpymist meets is 768 high, under a bar.
            assert!(one.size.height < 740, "{}", one.size.height);
        }
    }
}
