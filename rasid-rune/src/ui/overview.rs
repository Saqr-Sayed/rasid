use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use chrono::{Datelike, Local, TimeZone};
use rune::{Color, Cursor, El, GrowthSpec, LineCap, ScrollSpec, Shape, canvas, col, el, row, text};

use super::common;
use crate::data::TimelineRow;
use crate::i18n::{category_label, event_label, t, t_count, tf, Lang};
use crate::logic::dates;
use crate::logic::format::{event_duration, format_duration_lang};
use crate::logic::overview::ComputedOverview;
use crate::theme::Palette;
use crate::{Period, State, View};

const CHART_H: f32 = 176.0;

fn week_date_label(lang: Lang, raw: &str) -> String {
    if lang != Lang::En {
        return raw.to_string();
    }
    let Some((day, month)) = raw.split_once('/') else {
        return raw.to_string();
    };
    let Ok(month) = month.parse::<usize>() else {
        return raw.to_string();
    };
    let Ok(day) = day.parse::<u32>() else {
        return raw.to_string();
    };
    const MONTHS_EN: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    match MONTHS_EN.get(month.saturating_sub(1)) {
        Some(name) => format!("{name} {day}"),
        None => raw.to_string(),
    }
}

fn week_title(s: &State, lang: Lang) -> String {
    if s.week_offset == 0 {
        return t(lang, "overview.thisWeek");
    }
    let days = dates::days_of_week_for(s.week_offset, crate::i18n::week_start_dow(lang));
    let (Some(&first), Some(&last)) = (days.first(), days.last()) else {
        return t(lang, "overview.thisWeek");
    };
    let Some(d_first) = Local.timestamp_opt(first, 0).single() else {
        return t(lang, "overview.thisWeek");
    };
    let Some(d_last) = Local.timestamp_opt(last, 0).single() else {
        return t(lang, "overview.thisWeek");
    };
    let a = d_first.day().to_string();
    let b = d_last.day().to_string();
    let month_a = t(lang, &format!("months.{}", d_first.month0()));
    let month_b = t(lang, &format!("months.{}", d_last.month0()));
    if d_first.year() != d_last.year() {
        let year_a = d_first.year().to_string();
        let year_b = d_last.year().to_string();
        tf(
            lang,
            "overview.weekRangeCrossYear.format",
            &[
                ("a", &a),
                ("monthA", &month_a),
                ("yearA", &year_a),
                ("b", &b),
                ("monthB", &month_b),
                ("yearB", &year_b),
            ],
        )
    } else if d_first.month() != d_last.month() {
        tf(
            lang,
            "overview.weekRangeCrossMonth.format",
            &[("a", &a), ("monthA", &month_a), ("b", &b), ("monthB", &month_b)],
        )
    } else {
        tf(
            lang,
            "overview.weekRange.format",
            &[("a", &a), ("b", &b), ("month", &month_b)],
        )
    }
}

fn range_label(s: &State, lang: Lang) -> String {
    match s.period {
        Period::Day => week_title(s, lang),
        Period::Week => t(lang, "overview.last8Weeks"),
        Period::Month => Local
            .timestamp_opt(s.selected_day, 0)
            .single()
            .map(|d| d.year().to_string())
            .unwrap_or_default(),
    }
}

fn select_column(s: &mut State, period: Period, index: usize) {
    match period {
        Period::Day => s.select_day(index),
        Period::Week => s.select_week(7 - index as i64),
        Period::Month => {
            let year = Local
                .timestamp_opt(s.selected_day, 0)
                .single()
                .map(|d| d.year())
                .unwrap_or(1970);
            if let Some(dt) = Local.with_ymd_and_hms(year, index as u32 + 1, 1, 0, 0, 0).single() {
                s.selected_day = dt.timestamp();
                s.refresh();
            }
        }
    }
}

fn nav_button(key: &'static str, glyph: &str, enabled: bool, p: Palette, lang: Lang, prev: bool) -> El {
    let label = t(lang, if prev { "overview.prev" } else { "overview.next" });
    let base = el()
        .key(key)
        .size(32.0, 32.0)
        .center()
        .radius(10.0)
        .fill(if enabled { p.surface_soft } else { Color::TRANSPARENT })
        .border(1.0, if enabled { p.border } else { Color::TRANSPARENT });
    let glyph = text(glyph.to_string())
        .mirror_in_rtl()
        .font(common::style(18.0, 700.0))
        .color(if enabled { p.ink } else { p.ink_muted.alpha(0.35) });
    if enabled {
        base.key(key)
            .role("button")
            .label(label.to_string())
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .hover_fill(p.surface_soft)
            .press_fill(p.border)
            .on_press(move |s: &mut State| {
                if prev {
                    s.nav_prev();
                } else {
                    s.nav_next();
                }
            })
            .child(glyph)
    } else {
        base.child(glyph)
    }
}

fn day_title(s: &State, lang: Lang) -> String {
    let Some(dt) = Local.timestamp_opt(s.selected_day, 0).single() else {
        return range_label(s, lang);
    };
    let weekday = t(lang, &format!("weekdays.full.{}", dates::dow(s.selected_day) % 7));
    let month = t(lang, &format!("months.{}", dt.month0()));
    if lang == Lang::Ar {
        format!("{weekday}، {} {month}", dt.day())
    } else {
        format!("{weekday}, {} {month}", dt.day())
    }
}

pub fn page(s: &State, p: Palette, lang: Lang, dark: bool) -> El {
    let Some(ov) = s.snapshot.overview.as_ref() else {
        return col()
            .key("overview-loading")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .child(text("…").font(common::style(20.0, 600.0)).color(p.ink_muted));
    };

    let range = if s.period == Period::Day {
        day_title(s, lang)
    } else {
        range_label(s, lang)
    };
    let (prev_enabled, next_enabled) = match s.period {
        Period::Week => (s.week_offset < 7, s.week_offset > 0),
        _ => (true, true),
    };
    let day_label = if dates::start_of_day(s.snapshot.now) == s.selected_day {
        t(lang, "overview.today")
    } else {
        day_title(s, lang)
    };
    let (card1_label, card1_avg_label, card2_label, card2_avg_label) = match s.period {
        Period::Day => (
            day_label,
            t(lang, "overview.avgDayLabel"),
            week_title(s, lang),
            t(lang, "overview.avgWeekLabel"),
        ),
        Period::Week => (
            week_title(s, lang),
            t(lang, "overview.avgWeekLabel"),
            t(lang, "overview.thisMonth"),
            t(lang, "overview.avgMonthLabel"),
        ),
        Period::Month => (
            t(lang, "overview.thisMonth"),
            t(lang, "overview.avgMonthLabel"),
            t(lang, "overview.thisYear"),
            t(lang, "overview.avgMonthLabel"),
        ),
    };

    let meta = format!(
        "{} {}  ·  {} {}",
        card2_label,
        format_duration_lang(lang, Some(ov.card2_total.max(0))),
        card2_avg_label,
        format_duration_lang(lang, Some(ov.card2_avg.max(0)))
    );
    let head = row()
        .key("ov-head")
        .w_full()
        .center_y()
        .gap(12.0)
        .child(
            col()
                .key("ov-head-meta")
                .gap(3.0)
                .child(
                    text(range)
                        .key("ov-range-title")
                        .font(common::style(18.0, 900.0))
                        .color(p.ink),
                )
                .child(
                    text(meta)
                        .key("ov-range-meta")
                        .font(common::style(12.5, 600.0))
                        .color(p.ink_muted),
                ),
        )
        .child(el().grow(1.0))
        .child(nav_button("ov-prev", "‹", prev_enabled, p, lang, true))
        .child(nav_button("ov-next", "›", next_enabled, p, lang, false));

    let chart = chart(s, ov, ov.avg_line_secs, p, lang, dark);

    let top_card = common::panel(p)
        .key("overview-card")
        .padding(24.0)
        .shrink()
        .gap(20.0)
        .child(head)
        .child(chart);

    let timeline_col = timeline_preview(s, p, lang, dark);
    let breakdown = gauge_card(s, ov, p, lang, dark, &card1_label, &card1_avg_label);

    let main = col()
        .key("overview-main")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(18.0)
        .scroll_margin(18.0)
        .gap(16.0)
        .child(top_card)
        .child(breakdown);

    let page = row()
        .key("overview-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(16.0)
        .items_stretch();
    // Keep the vertical activity column physically left in both RTL and LTR.
    if lang.is_rtl() {
        page.child(main).child(timeline_col)
    } else {
        page.child(timeline_col).child(main)
    }
}

fn arc_path(cx: f32, cy: f32, r: f32, start_deg: f32, end_deg: f32) -> String {
    let (sx, sy) = (start_deg.to_radians(), end_deg.to_radians());
    let (x0, y0) = (cx + r * sx.cos(), cy + r * sx.sin());
    let (x1, y1) = (cx + r * sy.cos(), cy + r * sy.sin());
    let large = if end_deg - start_deg > 180.0 { 1 } else { 0 };
    format!("M {x0:.2} {y0:.2} A {r:.1} {r:.1} 0 {large} 1 {x1:.2} {y1:.2}")
}

fn ring_slices(s: &State, p: Palette, dark: bool) -> Vec<(String, i64, Color)> {
    let mut ribbon: Vec<(&str, i64)> = s
        .snapshot
        .ribbon
        .iter()
        .map(|(cat, secs)| (cat.as_str(), (*secs).max(0)))
        .filter(|(_, secs)| *secs > 0)
        .collect();
    ribbon.sort_by(|a, b| b.1.cmp(&a.1));
    let total: i64 = ribbon.iter().map(|(_, secs)| *secs).sum();
    if total <= 0 {
        return Vec::new();
    }
    let mut slices = Vec::new();
    let mut rest = 0i64;
    for (idx, (cat, secs)) in ribbon.iter().enumerate() {
        if idx < 3 {
            slices.push((
                category_label(s.lang(), cat),
                *secs,
                s.category_custom_color(cat, dark),
            ));
        } else {
            rest += *secs;
        }
    }
    if rest > 0 {
        let rest_label = t(s.lang(), "category.otherCategories");
        slices.push((rest_label, rest, p.ink_muted));
    }
    let _ = total;
    slices
}

fn gauge_card(
    s: &State,
    ov: &ComputedOverview,
    p: Palette,
    lang: Lang,
    dark: bool,
    card1_label: &str,
    card1_avg_label: &str,
) -> El {
    let slices = ring_slices(s, p, dark);
    let total: i64 = slices.iter().map(|(_, secs, _)| *secs).sum();

    // Ring: 200×200 view box, r=86, stroke=13, gaps of 5° between rounded slices.
    let track = "M 100 14 A 86 86 0 1 1 100 186 A 86 86 0 1 1 100 14";
    let mut shape = Shape::new()
        .stroke_svg(track, 13.0, LineCap::Round, p.track)
        .view_box(200.0, 200.0);
    if total > 0 {
        let gap = 5.0f32;
        let mut cursor = -90.0f32;
        for (_, secs, color) in &slices {
            let sweep = (*secs as f32 / total as f32) * 360.0;
            if sweep >= 359.5 {
                shape = shape.stroke_svg(track, 13.0, LineCap::Round, *color);
            } else if sweep > gap {
                let start = cursor + gap / 2.0;
                let end = cursor + sweep - gap / 2.0;
                let path = arc_path(100.0, 100.0, 86.0, start, end);
                shape = shape.stroke_svg(&path, 13.0, LineCap::Round, *color);
            }
            cursor += sweep;
        }
    }

    let delta = ov.card1_total - ov.card1_avg;
    let delta_color = if delta > 0 { p.positive } else { p.ink_muted };
    let delta_text = if delta == 0 {
        format!("{} {}", card1_avg_label, format_duration_lang(lang, Some(ov.card1_avg.max(0))))
    } else {
        let sign = if delta > 0 { "+" } else { "−" };
        format!(
            "{sign}{} {}",
            format_duration_lang(lang, Some(delta.abs())),
            t(lang, "overview.vsAverage")
        )
    };

    let ring = el()
        .key("ov-ring")
        .size(220.0, 220.0)
        .center()
        .shrink()
        .child(canvas(shape).size(220.0, 220.0))
        .child(
            el()
                .absolute(0.0, 0.0)
                .size(220.0, 220.0)
                .center()
                .child(
                    col()
                        .items_center()
                        .gap(3.0)
                        .child(
                            text(card1_label.to_string())
                                .font(common::style(12.5, 700.0))
                                .color(p.ink_muted),
                        )
                        .child(
                            text(format_duration_lang(lang, Some(ov.card1_total.max(0))))
                                .font(common::style(32.0, 900.0))
                                .color(p.ink),
                        )
                        .child(
                            text(delta_text)
                                .font(common::style(12.0, 700.0))
                                .color(delta_color),
                        ),
                ),
        );

    // Category cards fill the wide breakdown panel with share bars and percentages.
    let mut legend = col()
        .key("ov-legend")
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0);
    for (idx, (label, secs, color)) in slices.iter().enumerate() {
        let pct = if total > 0 {
            ((*secs as f64 * 100.0) / total as f64).round().clamp(0.0, 100.0)
        } else {
            0.0
        };
        let pct_label = format!("{}%", crate::i18n::num(lang, pct.round() as i64));
        let mut bar = row()
            .key(format!("ov-legend-bar-{idx}"))
            .w_full()
            .h(6.0)
            .radius(3.0)
            .fill(p.track)
            .child(
                el()
                    .grow(pct.max(0.5) as f32)
                    .h(6.0)
                    .radius(3.0)
                    .fill(*color),
            );
        if pct < 99.5 {
            bar = bar.child(el().grow((100.0 - pct).max(0.0) as f32).h(6.0));
        }
        legend = legend.child(
            col()
                .key(format!("ov-legend-{idx}"))
                .w_full()
                .gap(7.0)
                .padding(12.0)
                .radius(12.0)
                .fill(p.surface_soft.alpha(0.42))
                .border(1.0, p.border)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(10.0)
                        .child(
                            el()
                                .size(9.0, 9.0)
                                .radius(5.0)
                                .fill(*color)
                                .shrink(),
                        )
                        .child(
                            text(label.clone())
                                .font(common::style(13.5, 700.0))
                                .color(p.ink)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            text(format_duration_lang(lang, Some(*secs)))
                                .font(common::style(13.0, 800.0))
                                .color(p.ink)
                                .shrink(),
                        )
                        .child(
                            text(pct_label)
                                .key(format!("ov-legend-pct-{idx}"))
                                .font(common::style(12.0, 700.0))
                                .color(p.ink_muted)
                                .shrink(),
                        ),
                )
                .child(bar),
        );
    }
    if slices.is_empty() {
        legend = legend.child(
            text(t(lang, "analysis.empty.data"))
                .key("ov-legend-empty")
                .font(common::style(13.0, 500.0))
                .color(p.ink_muted),
        );
    }

    let center = row()
        .key("ov-gauge-center")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .gap(36.0)
        .child(ring)
        .child(legend);

    common::panel(p)
        .key("overview-gauge")
        .w_full()
        .shrink()
        .min_w(0.0)
        .padding(24.0)
        .gap(18.0)
        .child(
            text(t(lang, "overview.breakdown"))
                .font(common::style(15.0, 800.0))
                .color(p.ink),
        )
        .child(center)
}

fn chart(
    s: &State,
    ov: &crate::logic::overview::ComputedOverview,
    avg_line_secs: i64,
    p: Palette,
    lang: Lang,
    dark: bool,
) -> El {
    let max_total = ov.columns.iter().map(|c| c.total_secs).max().unwrap_or(0);
    let max_secs = max_total.max(avg_line_secs).max(1);
    let max_hours = ((max_secs as f64 / 3600.0).ceil() as i64).max(1);
    // Keep the hour axis to at most six labels, even on long tracked days.
    let mut step = match s.period {
        Period::Day => 2i64,
        Period::Week => 5,
        Period::Month => 10,
    };
    while max_hours / step + 1 > 6 {
        step = match step {
            2 => 5,
            5 => 10,
            10 => 20,
            20 => 50,
            other => other * 2,
        };
    }
    let mut ticks: Vec<i64> = (0..=max_hours).step_by(step as usize).collect();
    if ticks.last().copied() != Some(max_hours) {
        ticks.push(max_hours);
    }
    let plot_top = CHART_H;
    let wrapper_h = CHART_H + 44.0;

    let mut chart_el = el().key("ov-chart").grow(1.0).min_w(0.0).h(wrapper_h);

    // Horizontal grid lines (non-interactive, behind the columns).
    for &h in &ticks {
        let y = plot_top - (h as f32 / max_hours as f32) * CHART_H;
        let y = y.clamp(0.0, plot_top - 1.0);
        chart_el = chart_el.child(
            el().key(format!("ov-grid-{h}"))
                .absolute(0.0, y)
                .w_full()
                .h(1.0)
                .fill(p.border.alpha(0.75)),
        );
    }
    let avg_ratio = (avg_line_secs.max(0) as f32 / (max_hours as f32 * 3600.0)).clamp(0.0, 1.0);
    let avg_y = (plot_top - avg_ratio * CHART_H).clamp(0.0, plot_top - 1.0);
    chart_el = chart_el.child(
        el().key("ov-avg")
            .absolute(0.0, avg_y)
            .w_full()
            .h(2.0)
            .fill(p.accent.alpha(0.7)),
    );

    let bar_w = match s.period {
        Period::Day => 30.0,
        Period::Week => 46.0,
        Period::Month => 24.0,
    };

    let period = s.period;
    let mut cols = row().w_full().h(wrapper_h).gap(6.0).items_start();
    for (idx, c) in ov.columns.iter().enumerate() {
        let (label, sub) = match s.period {
            Period::Day => (
                t(lang, &format!("weekdays.full.{}", idx % 7)),
                c.sub.clone(),
            ),
            Period::Week => (week_date_label(lang, &c.label), week_date_label(lang, &c.sub)),
            Period::Month => (t(lang, &format!("months.{}", idx % 12)), String::new()),
        };
        let bar_h = (((c.total_secs.max(0) as f32) / (max_hours as f32 * 3600.0)) * CHART_H)
            .round()
            .max(4.0)
            .min(CHART_H);
        let over_h = (((c.over_secs.max(0) as f32) / (max_hours as f32 * 3600.0)) * CHART_H)
            .round()
            .min(bar_h);
        let fill = if c.is_today {
            p.accent
        } else if c.is_selected {
            p.accent_2
        } else if dark {
            p.track.brightness(1.6)
        } else {
            p.border.brightness(0.86)
        };
        let mut bar = col()
            .w(bar_w)
            .h(bar_h)
            .radius(6.0)
            .fill(fill)
            .items_stretch()
            .justify_start();
        if over_h > 0.0 {
            bar = bar.child(
                el().w_full()
                    .h(over_h)
                    .radius(6.0)
                    .fill(p.danger),
            );
        }
        let label_color = if c.is_today { p.accent } else { p.ink_muted };
        let mut column = col()
            .key(format!("ov-col-{}", c.key))
            .role("button")
            .label(format!("{label} {sub}"))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .grow(1.0)
            .h(wrapper_h)
            .px(4.0)
            .gap(3.0)
            .items_center()
            .radius(12.0)
            .fill(if c.is_selected { p.surface_soft } else { Color::TRANSPARENT })
            .hover_fill(p.surface_soft.alpha(0.7))
            .press_fill(p.surface_soft)
            .on_press(move |s: &mut State| select_column(s, period, idx))
            .child(
                col()
                    .h(CHART_H)
                    .items_center()
                    .justify_end()
                    .child(bar),
            )
            .child(
                text(label)
                    .font(common::style(12.0, if c.is_today { 800.0 } else { 600.0 }))
                    .color(label_color),
            );
        if !sub.is_empty() {
            column = column.child(
                text(sub)
                    .font(common::style(12.0, if c.is_today { 800.0 } else { 500.0 }))
                    .color(label_color),
            );
        }
        cols = cols.child(column);
    }
    chart_el = chart_el.child(cols);

    let mut axis = col()
        .w(32.0)
        .h(CHART_H)
        .justify_between()
        .items_end();
    for &h in ticks.iter().rev() {
        axis = axis.child(
            text(h.to_string())
                .font(common::style(12.0, 500.0))
                .color(p.ink_muted),
        );
    }

    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_start()
        .child(chart_el)
        .child(axis)
}

const PREVIEW_ROW_ESTIMATE: f32 = 56.0;

fn timeline_preview(s: &State, p: Palette, lang: Lang, dark: bool) -> El {
    let count_label = t_count(lang, "timeline.eventCount", s.snapshot.logs.len() as i64);
    let header = col()
        .key("ov-timeline-head")
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(t(lang, "timeline.title"))
                        .font(common::style(16.5, 900.0))
                        .color(p.ink)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    common::text_button("ov-timeline-all", &t(lang, "app.viewAll"), p, false)
                        .on_press(|s: &mut State| s.switch_view(View::Timeline)),
                ),
        )
        .child(
            text(count_label)
                .font(common::style(12.5, 600.0))
                .color(p.ink_muted),
        );

    let mut body = col()
        .key("ov-preview-list")
        .w_full()
        .gap(4.0)
        .padding(2.0)
        .growth(GrowthSpec::default());
    if s.snapshot.logs.is_empty() {
        body = body.child(
            text(t(lang, "timeline.empty.events"))
                .key("ov-logs-empty")
                .font(common::style(13.5, 500.0))
                .color(p.ink_muted)
                .padding(12.0),
        );
    } else {
        let mut hasher = DefaultHasher::new();
        s.snapshot.logs.len().hash(&mut hasher);
        for row in &s.snapshot.logs {
            row.id.hash(&mut hasher);
        }
        let version = hasher.finish();
        body = body
            .virtual_rows(
                s.snapshot.logs.len(),
                PREVIEW_ROW_ESTIMATE,
                |s: &State, i| Cow::Owned(format!("ov-log-{}", s.snapshot.logs[i].id)),
                move |s: &State, i| {
                    preview_row(&s.snapshot.logs[i], p, lang, dark, s.snapshot.now, s)
                },
            )
            .virtual_rows_version(version);
    }

    common::panel(p)
        .key("ov-timeline-panel")
        .w(316.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .padding(24.0)
        .gap(16.0)
        .child(header)
        .child(
            col()
                .key("ov-timeline-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .scroll_edge_fade(18.0)
                .scroll_margin(18.0)
                .child(body),
        )
}

fn preview_row(
    r: &TimelineRow,
    p: Palette,
    lang: Lang,
    dark: bool,
    now: i64,
    s: &State,
) -> El {
    let id = r.id;
    let time = common::clock(r.start_time);
    let accessible_label = if r.is_system() {
        let mut parts = vec![time.clone(), event_label(lang, &r.detail)];
        if !r.window_title.is_empty() {
            parts.push(r.window_title.clone());
        }
        if let Some(dur) = r.duration {
            parts.push(format_duration_lang(lang, Some(dur.max(0))));
        }
        parts.join(" · ")
    } else {
        let secs = event_duration(r.start_time, r.duration, now).max(0);
        let mut parts = vec![
            time.clone(),
            r.app_label(),
            format_duration_lang(lang, Some(secs)),
        ];
        if !r.window_title.is_empty() {
            parts.push(r.window_title.clone());
        }
        parts.join(" · ")
    };
    let mut entry = col()
        .w_full()
        .gap(3.0)
        .padding(10.0)
        .radius(10.0)
        .hover_fill(p.surface_soft)
        .role("button")
        .label(accessible_label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.expanded_id = Some(id);
            s.switch_view(View::Timeline);
            tx.scroll_into_view_in("tl-scroll", format!("log-{id}"));
        });
    let mut line = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(time)
                .font(common::style(12.5, 600.0))
                .color(p.ink_muted)
                .shrink(),
        );

    if r.is_system() {
        line = line
            .child(
                el()
                    .size(8.0, 8.0)
                    .radius(4.0)
                    .fill(p.ink_muted.alpha(0.4))
                    .shrink(),
            )
            .child(
                text(event_label(lang, &r.detail))
                    .font(common::style(13.0, 600.0))
                    .color(p.ink_muted)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            );
        if let Some(dur) = r.duration {
            line = line.child(
                text(format_duration_lang(lang, Some(dur.max(0))))
                    .font(common::style(12.0, 600.0))
                    .color(p.ink_muted)
                    .shrink(),
            );
        }
    } else {
        let color = s.category_custom_color(&r.category, dark);
        let secs = event_duration(r.start_time, r.duration, now).max(0);
        line = line
            .child(el().size(8.0, 8.0).radius(4.0).fill(color).shrink())
            .child(
                text(r.app_label())
                    .font(common::style(13.5, 700.0))
                    .color(p.ink)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                text(format_duration_lang(lang, Some(secs)))
                    .font(common::style(12.0, 600.0))
                    .color(p.ink_muted)
                    .shrink(),
            );
    }
    entry = entry.child(line);
    if !r.is_system() && !r.window_title.is_empty() {
        entry = entry.child(
            text(r.window_title.clone())
                .font(common::style(12.0, 500.0))
                .color(p.ink_muted)
                .w_full()
                .truncate(),
        );
    }
    entry
}


#[cfg(test)]
mod tests {
    use super::week_date_label;
    use crate::i18n::Lang;

    #[test]
    fn english_week_labels_use_unambiguous_month_names() {
        assert_eq!(week_date_label(Lang::En, "07/11"), "Nov 7");
        assert_eq!(week_date_label(Lang::En, "7/1"), "Jan 7");
        assert_eq!(week_date_label(Lang::En, "not-a-date"), "not-a-date");
        assert_eq!(week_date_label(Lang::Ar, "07/11"), "07/11");
    }
}
