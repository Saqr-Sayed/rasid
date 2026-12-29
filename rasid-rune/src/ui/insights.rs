use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rune::{Color, Direction, El, GrowthSpec, ScrollSpec, col, el, row, text};

use super::common;
use crate::i18n::{category_label, num, t, t_count, tf, tf_count, Lang};
use crate::logic::format::{event_duration, format_duration_lang};
use crate::theme::Palette;

fn stat_card(
    key: &'static str,
    title: String,
    value: String,
    detail: Option<String>,
    accent: Color,
    p: Palette,
) -> El {
    let mut body = col()
        .gap(6.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(el().size(8.0, 8.0).radius(4.0).fill(accent))
                .child(
                    text(title)
                        .font(common::style(12.5, 700.0))
                        .color(p.ink_muted),
                ),
        )
        .child(
            text(value)
                .font(common::style(22.0, 800.0))
                .color(p.ink)
                .truncate(),
        );
    if let Some(detail) = detail {
        body = body.child(
            text(detail)
                .font(common::style(12.0, 600.0))
                .color(p.ink_muted)
                .truncate(),
        );
    }
    col()
        .key(key)
        .min_h(118.0)
        .grow(1.0)
        .min_w(0.0)
        .padding(16.0)
        .radius(14.0)
        .fill(p.surface_soft.alpha(0.55))
        .border(1.0, p.border)
        .gap(6.0)
        .child(body)
}

fn option_value(pair: &Option<(String, i64)>, lang: Lang) -> (String, Option<String>) {
    match pair {
        Some((label, secs)) => (label.clone(), Some(format_duration_lang(lang, Some(*secs)))),
        None => (t(lang, "insights.none"), None),
    }
}



fn heatmap_section(s: &crate::State, p: Palette, lang: Lang) -> El {
    let Some(ins) = s.snapshot.insights.as_ref() else {
        return col();
    };
    let max = ins
        .heatmap
        .iter()
        .flat_map(|row| row.iter())
        .copied()
        .max()
        .unwrap_or(0);
    let mut legend = row()
        .key("heat-legend")
        .gap(5.0)
        .center_y()
        .child(
            text(t(lang, "insights.heat.less"))
                .font(common::style(11.0, 600.0))
                .color(p.ink_muted),
        );
    for alpha in [0.0f32, 0.35, 0.7, 1.0] {
        legend = legend.child(
            el()
                .size(10.0, 10.0)
                .radius(3.0)
                .fill(if alpha == 0.0 { p.track.alpha(0.5) } else { p.accent.alpha(0.08 + 0.87 * alpha) }),
        );
    }
    legend = legend.child(
        text(t(lang, "insights.heat.more"))
            .font(common::style(11.0, 600.0))
            .color(p.ink_muted),
    );
    let mut grid = col()
        .key("insights-heatmap")
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(t(lang, "insights.heatmap"))
                        .font(common::style(15.0, 800.0))
                        .color(p.ink)
                        .grow(1.0),
                )
                .child(legend),
        );
    let mut rows = col().w_full().gap(4.0);
    for d in 0..7u32 {
        let mut row_cells = row().w_full().dir(Direction::Ltr).gap(3.0).center_y();
        row_cells = row_cells.child(
            text(t(lang, &format!("weekdays.short.{d}")))
                .font(common::style(11.0, 700.0))
                .color(p.ink_muted)
                .w(38.0)
                .shrink(),
        );
        for h in 0..24usize {
            let secs = ins.heatmap[d as usize][h];
            let alpha = if max > 0 {
                0.08 + 0.87 * (secs as f32 / max as f32)
            } else {
                0.0
            };
            let label = tf(
                lang,
                "insights.heatCell",
                &[
                    ("day", &t(lang, &format!("weekdays.short.{d}"))),
                    ("hour", &format!("{h:02}:00")),
                    ("duration", &format_duration_lang(lang, Some(secs))),
                ],
            );
            row_cells = row_cells.child(
                el()
                    .key(format!("heat-{d}-{h}"))
                    .role("img")
                    .label(label)
                    .grow(1.0)
                    .min_w(0.0)
                    .h(16.0)
                    .radius(4.0)
                    .fill(if secs > 0 { p.accent.alpha(alpha) } else { p.track.alpha(0.5) }),
            );
        }
        rows = rows.child(row_cells);
    }
    grid = grid.child(rows);
    let mut axis = row().key("heat-axis").w_full().dir(Direction::Ltr).gap(3.0).center_y();
    axis = axis.child(el().w(38.0).shrink());
    for h in 0..24usize {
        let label = if h % 3 == 0 { format!("{h:02}:00") } else { String::new() };
        axis = axis.child(
            el()
                .key(format!("heat-hour-{h}"))
                .grow(1.0)
                .min_w(0.0)
                .center()
                .child(
                    text(label)
                        .font(common::style(10.0, 600.0))
                        .color(p.ink_muted),
                ),
        );
    }
    grid = grid.child(axis);
    grid
}

fn goal_cards(s: &crate::State, p: Palette, lang: Lang) -> El {
    let col_goals = col()
        .key("insights-goals")
        .w_full()
        .gap(10.0)
        .child(
            text(t(lang, "insights.goals"))
                .font(common::style(15.0, 800.0))
                .color(p.ink),
        );
    if s.snapshot.goal_progress.is_empty() {
        return col_goals.child(
            text(t(lang, "insights.noGoals"))
                .key("insights-no-goals")
                .font(common::style(12.5, 500.0))
                .color(p.ink_muted),
        );
    }
    let mut cards = row().key("goal-cards").w_full().flex_wrap().gap(12.0);
    for gp in &s.snapshot.goal_progress {
        let key = gp.goal.key();
        let label = if gp.goal.kind == "category" {
            category_label(lang, &gp.goal.target)
        } else {
            gp.label.clone()
        };
        let direction = t(
            lang,
            if gp.goal.is_min() {
                "settings.goals.direction.min"
            } else {
                "settings.goals.direction.max"
            },
        );
        let usage = format!(
            "{} / {}",
            format_duration_lang(lang, Some(gp.used_secs.max(0))),
            format_duration_lang(lang, Some(gp.goal.minutes * 60))
        );
        let status = t(lang, if gp.met { "insights.met" } else { "insights.notMet" });
        let streak = t_count(lang, "insights.streakDays", gp.streak as i64);
        let bar_color = if gp.met { p.positive } else { p.accent };
        let card = col()
            .key(format!("goal-card-{key}"))
            .w(240.0)
            .min_h(136.0)
            .grow(1.0)
            .padding(16.0)
            .radius(14.0)
            .fill(p.surface_soft.alpha(0.55))
            .border(1.0, p.border)
            .gap(7.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(
                        text(label)
                            .font(common::style(14.0, 800.0))
                            .color(p.ink)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(
                        text(direction)
                            .font(common::style(11.0, 700.0))
                            .color(p.ink_muted),
                    ),
            )
            .child(
                text(usage)
                    .font(common::style(20.0, 800.0))
                    .color(p.ink)
                    .truncate(),
            )
            .child(
                el()
                    .key(format!("goal-track-{key}"))
                    .w_full()
                    .h(6.0)
                    .radius(3.0)
                    .fill(p.track)
                    .child(
                        el()
                            .key(format!("goal-fill-{key}"))
                            .w_frac((gp.percent / 100.0).clamp(0.0, 1.0) as f32)
                            .h(6.0)
                            .radius(3.0)
                            .fill(bar_color),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(
                        text(status)
                            .font(common::style(12.0, 700.0))
                            .color(if gp.met { p.positive } else { p.ink_muted })
                            .grow(1.0),
                    )
                    .child(
                        text(streak)
                            .font(common::style(11.5, 600.0))
                            .color(p.ink_muted),
                    ),
            );
        cards = cards.child(card);
    }
    col_goals.child(cards)
}

fn limit_streak_cards(s: &crate::State, p: Palette, lang: Lang) -> El {
    let col_streaks = col()
        .key("insights-streaks")
        .w_full()
        .gap(10.0)
        .child(
            text(t(lang, "insights.streaks"))
                .font(common::style(15.0, 800.0))
                .color(p.ink),
        );
    if s.snapshot.limit_streaks.is_empty() {
        return col_streaks.child(
            text(t(lang, "insights.noStreaks"))
                .key("insights-no-streaks")
                .font(common::style(12.5, 500.0))
                .color(p.ink_muted),
        );
    }
    let mut cards = row().key("streak-cards").w_full().flex_wrap().gap(12.0);
    for item in &s.snapshot.limit_streaks {
        let key = format!("streak-{}:{}", item.kind, item.target);
        let label = if item.kind == "category" {
            category_label(lang, &item.target)
        } else {
            item.target.clone()
        };
        let days = t_count(lang, "insights.streakDays", item.streak as i64);
        let limit = tf_count(
            lang,
            "insights.limitDaily",
            item.minutes,
            &[("minutes", &num(lang, item.minutes))],
        );
        cards = cards.child(
            col()
                .key(key)
                .w(210.0)
                .grow(1.0)
                .gap(4.0)
                .padding(14.0)
                .radius(12.0)
                .fill(p.surface_soft.alpha(0.55))
                .border(1.0, p.border)
                .child(
                    text(label)
                        .font(common::style(13.0, 700.0))
                        .color(p.ink)
                        .truncate(),
                )
                .child(
                    text(days)
                        .font(common::style(18.0, 800.0))
                        .color(p.info),
                )
                .child(
                    text(limit)
                        .font(common::style(11.5, 600.0))
                        .color(p.ink_muted),
                ),
        );
    }
    col_streaks.child(cards)
}


const ACTIVITY_ROW_ESTIMATE: f32 = 42.0;

fn activity_rows_version(rows: &[crate::data::TimelineRow]) -> u64 {
    let mut hasher = DefaultHasher::new();
    rows.len().hash(&mut hasher);
    for row in rows {
        row.id.hash(&mut hasher);
    }
    hasher.finish()
}

fn activity_row(
    s: &crate::State,
    r: &crate::data::TimelineRow,
    p: Palette,
    lang: Lang,
) -> El {
    let secs = event_duration(r.start_time, r.duration, s.snapshot.now).max(0);
    let label = if !r.site.is_empty() {
        if r.site_friendly.is_empty() { r.site.clone() } else { r.site_friendly.clone() }
    } else {
        r.app_label()
    };
    row()
        .w_full()
        .center_y()
        .gap(10.0)
        .py(7.0)
        .px(8.0)
        .radius(8.0)
        .fill(p.surface_soft.alpha(0.35))
        .child(
            text(common::clock(r.start_time))
                .font(common::style(12.0, 600.0))
                .color(p.ink_muted)
                .w(50.0)
                .shrink(),
        )
        .child(el().size(7.0, 7.0).radius(4.0).fill(p.accent).shrink())
        .child(
            text(label)
                .font(common::style(13.0, 700.0))
                .color(p.ink)
                .shrink(),
        )
        .child(
            text(r.window_title.clone())
                .font(common::style(12.5, 500.0))
                .color(p.ink_muted)
                .grow(1.0)
                .truncate(),
        )
        .child(
            text(format_duration_lang(lang, Some(secs)))
                .font(common::style(12.0, 600.0))
                .color(p.ink_muted)
                .w(74.0)
                .shrink(),
        )
}

fn activity_section(s: &crate::State, p: Palette, lang: Lang) -> El {
    if s.snapshot.insight_rows.is_empty() {
        return col();
    }
    let rows = s.snapshot.insight_rows.clone();
    let version = activity_rows_version(&rows);
    let list = col()
        .key("insights-activity-list")
        .w_full()
        .gap(3.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows.len(),
            ACTIVITY_ROW_ESTIMATE,
            |s: &crate::State, i| Cow::Owned(format!("insight-log-{}", s.snapshot.insight_rows[i].id)),
            move |s: &crate::State, i| activity_row(s, &s.snapshot.insight_rows[i], p, lang),
        )
        .virtual_rows_version(version);
    col()
        .key("insights-activity")
        .w_full()
        .gap(8.0)
        .child(
            text(t(lang, "insights.activity"))
                .font(common::style(15.0, 800.0))
                .color(p.ink),
        )
        .child(
            col()
                .key("insights-activity-scroll")
                .w_full()
                .h(280.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(list),
        )
}

fn review_note_card(s: &crate::State, p: Palette, lang: Lang) -> El {
    col()
        .key("insights-review")
        .w_full()
        .padding(16.0)
        .radius(14.0)
        .gap(10.0)
        .fill(p.surface_soft.alpha(0.55))
        .border(1.0, p.border)
        .child(
            text(t(lang, "insights.review"))
                .font(common::style(14.0, 800.0))
                .color(p.ink),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    common::field(&s.review_note_edit, p, 40.0)
                        .key("review-note")
                        .label(t(lang, "insights.review"))
                        .placeholder(t(lang, "insights.reviewPlaceholder"), p.ink_muted)
                        .on_edit(|s: &mut crate::State| &mut s.review_note_edit)
                        .grow(1.0)
                        .min_w(220.0),
                )
                .child(
                    common::primary_button("review-save", &t(lang, "insights.reviewSave"), p)
                        .on_press(|s: &mut crate::State| s.save_review_note()),
                ),
        )
}

pub fn page(s: &crate::State, p: Palette, lang: Lang) -> El {
    let Some(ins) = s.snapshot.insights.as_ref() else {
        return col()
            .key("insights-loading")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .child(text("…").font(common::style(20.0, 600.0)).color(p.ink_muted));
    };

    if ins.week_total == 0 && ins.prev_week_total == 0 {
        return common::panel(p)
            .key("insights-page")
            .grow(1.0)
            .min_h(0.0)
            .padding(20.0)
            .gap(16.0)
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .gap(14.0)
                    .padding(4.0)
                    .child(
                        text(t(lang, "insights.empty"))
                            .key("insights-empty")
                            .font(common::style(14.5, 600.0))
                            .color(p.ink_muted),
                    )
                    .child(goal_cards(s, p, lang))
                    .child(limit_streak_cards(s, p, lang))
                    .child(review_note_card(s, p, lang)),
            );
    }

    let delta = ins.week_total - ins.prev_week_total;
    let delta_text = if ins.prev_week_total == 0 {
        t(lang, "insights.noPrev")
    } else if delta == 0 {
        format!("{} {}", t(lang, "insights.prevWeek"), format_duration_lang(lang, Some(ins.prev_week_total)))
    } else {
        let d = format_duration_lang(lang, Some(delta.abs()));
        tf(
            lang,
            if delta > 0 { "insights.deltaUp" } else { "insights.deltaDown" },
            &[("d", &d)],
        )
    };
    let delta_color = if ins.prev_week_total == 0 || delta == 0 {
        p.ink_muted
    } else if delta > 0 {
        p.accent_2
    } else {
        p.positive
    };

    let hero = row()
        .key("insight-total")
        .w_full()
        .center_y()
        .padding(18.0)
        .radius(16.0)
        .fill(p.surface_soft.alpha(0.55))
        .border(1.0, p.border)
        .gap(16.0)
        .child(
            col()
                .gap(4.0)
                .grow(1.0)
                .child(
                    text(t(lang, "insights.total"))
                        .font(common::style(13.0, 700.0))
                        .color(p.ink_muted),
                )
                .child(
                    text(format_duration_lang(lang, Some(ins.week_total.max(0))))
                        .font(common::style(34.0, 900.0))
                        .color(p.ink),
                ),
        )
        .child(
            text(delta_text)
                .font(common::style(13.0, 700.0))
                .color(delta_color),
        );

    let (top_app, app_secs) = option_value(&ins.top_app, lang);
    let (top_site, site_secs) = option_value(&ins.top_site, lang);
    let top_cat = match &ins.top_category {
        Some((cat, secs)) => (category_label(lang, cat), Some(format_duration_lang(lang, Some(*secs)))),
        None => (t(lang, "insights.none"), None),
    };
    let (longest, longest_secs) = option_value(&ins.longest_block, lang);
    let peak = ins
        .peak_hour
        .map(|h| format!("{h:02}:00"))
        .unwrap_or_else(|| t(lang, "insights.none"));

    let grid = col()
        .key("insights-grid")
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(stat_card(
                    "insight-active-days",
                    t(lang, "insights.activeDays"),
                    t_count(lang, "insights.days", ins.active_days as i64),
                    None,
                    p.info,
                    p,
                ))
                .child(stat_card(
                    "insight-top-app",
                    t(lang, "insights.topApp"),
                    top_app,
                    app_secs,
                    p.accent,
                    p,
                ))
                .child(stat_card(
                    "insight-top-site",
                    t(lang, "insights.topSite"),
                    top_site,
                    site_secs,
                    p.accent_2,
                    p,
                )),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(stat_card(
                    "insight-top-category",
                    t(lang, "insights.topCategory"),
                    top_cat.0,
                    top_cat.1,
                    p.positive,
                    p,
                ))
                .child(stat_card(
                    "insight-peak-hour",
                    t(lang, "insights.peakHour"),
                    peak,
                    None,
                    p.info,
                    p,
                ))
                .child(stat_card(
                    "insight-longest-block",
                    t(lang, "insights.longestBlock"),
                    longest_secs.unwrap_or_else(|| t(lang, "insights.none")),
                    Some(longest),
                    p.accent,
                    p,
                )),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(stat_card(
                    "insight-switches",
                    t(lang, "insights.switches"),
                    num(lang, ins.switches as i64),
                    None,
                    p.accent_2,
                    p,
                ))
                .child(stat_card(
                    "insight-night",
                    t(lang, "insights.night"),
                    format_duration_lang(lang, Some(ins.night_total.max(0))),
                    None,
                    p.info,
                    p,
                ))
                .child(stat_card(
                    "insight-away",
                    t(lang, "insights.away"),
                    format_duration_lang(lang, Some(ins.away_total.max(0))),
                    None,
                    p.accent_2,
                    p,
                )),
        );

    common::panel(p)
        .key("insights-page")
        .grow(1.0)
        .min_h(0.0)
        .padding(20.0)
        .gap(16.0)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .gap(14.0)
                .padding(4.0)
                .child(hero)
                .child(grid)
                .child(heatmap_section(s, p, lang))
                .child(activity_section(s, p, lang))
                .child(goal_cards(s, p, lang))
                .child(limit_streak_cards(s, p, lang))
                .child(review_note_card(s, p, lang)),
        )
}
