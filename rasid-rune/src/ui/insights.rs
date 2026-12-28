use rune::{Color, El, ScrollSpec, col, el, row, text};

use super::common;
use crate::i18n::{category_label, t, tf, Lang};
use crate::logic::format::format_duration;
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
        .w(230.0)
        .min_h(118.0)
        .grow(1.0)
        .padding(16.0)
        .radius(14.0)
        .fill(p.surface_soft.alpha(0.55))
        .border(1.0, p.border)
        .gap(6.0)
        .child(body)
}

fn option_value(pair: &Option<(String, i64)>, lang: Lang) -> (String, Option<String>) {
    match pair {
        Some((label, secs)) => (label.clone(), Some(format_duration(Some(*secs)))),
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
    let mut grid = col()
        .key("insights-heatmap")
        .w_full()
        .gap(10.0)
        .child(
            text(t(lang, "insights.heatmap"))
                .font(common::style(15.0, 800.0))
                .color(p.ink),
        );
    let mut rows = col().w_full().gap(4.0);
    for d in 0..7u32 {
        let mut row_cells = row().gap(3.0).center_y();
        row_cells = row_cells.child(
            text(t(lang, &format!("weekdays.short.{d}")))
                .font(common::style(11.0, 700.0))
                .color(p.ink_muted)
                .w(34.0),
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
                    ("duration", &format_duration(Some(secs))),
                ],
            );
            row_cells = row_cells.child(
                el()
                    .key(format!("heat-{d}-{h}"))
                    .role("img")
                    .label(label)
                    .size(14.0, 14.0)
                    .radius(3.0)
                    .fill(if secs > 0 { p.accent.alpha(alpha) } else { p.track.alpha(0.5) }),
            );
        }
        rows = rows.child(row_cells);
    }
    grid = grid.child(rows);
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
            format_duration(Some(gp.used_secs.max(0))),
            format_duration(Some(gp.goal.minutes * 60))
        );
        let status = t(lang, if gp.met { "insights.met" } else { "insights.notMet" });
        let streak = if gp.streak == 1 {
            crate::i18n::tf(lang, "insights.streakDayOne", &[])
        } else {
            crate::i18n::tf(lang, "insights.streakDays", &[("n", &gp.streak.to_string())])
        };
        let bar_color = if gp.met { p.positive } else { p.accent };
        let fill_w = (180.0 * gp.percent as f32 / 100.0).clamp(0.0, 180.0);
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
                    .w_full()
                    .h(6.0)
                    .radius(3.0)
                    .fill(p.track)
                    .child(el().w(fill_w).h(6.0).radius(3.0).fill(bar_color)),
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
        let days = if item.streak == 1 {
            t(lang, "insights.streakDayOne")
        } else {
            crate::i18n::tf(lang, "insights.streakDays", &[("n", &item.streak.to_string())])
        };
        let limit = tf(
            lang,
            "insights.limitDaily",
            &[("minutes", &item.minutes.to_string())],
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
        format!("{} {}", t(lang, "insights.prevWeek"), format_duration(Some(ins.prev_week_total)))
    } else {
        let d = format_duration(Some(delta.abs()));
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

    let hero = col()
        .key("insight-total")
        .w_full()
        .padding(18.0)
        .radius(16.0)
        .fill(p.surface_soft.alpha(0.55))
        .border(1.0, p.border)
        .gap(4.0)
        .child(
            text(t(lang, "insights.total"))
                .font(common::style(13.0, 700.0))
                .color(p.ink_muted),
        )
        .child(
            text(format_duration(Some(ins.week_total.max(0))))
                .font(common::style(34.0, 900.0))
                .color(p.ink),
        )
        .child(
            text(delta_text)
                .font(common::style(13.0, 700.0))
                .color(delta_color),
        );

    let (top_app, app_secs) = option_value(&ins.top_app, lang);
    let (top_site, site_secs) = option_value(&ins.top_site, lang);
    let top_cat = match &ins.top_category {
        Some((cat, secs)) => (category_label(lang, cat), Some(format_duration(Some(*secs)))),
        None => (t(lang, "insights.none"), None),
    };
    let (longest, longest_secs) = option_value(&ins.longest_block, lang);
    let peak = ins
        .peak_hour
        .map(|h| format!("{h:02}:00"))
        .unwrap_or_else(|| t(lang, "insights.none"));

    let grid = row()
        .key("insights-grid")
        .w_full()
        .flex_wrap()
        .gap(12.0)
        .child(stat_card(
            "insight-active-days",
            t(lang, "insights.activeDays"),
            if ins.active_days == 1 {
                t(lang, "insights.dayOne")
            } else {
                tf(lang, "insights.days", &[("n", &ins.active_days.to_string())])
            },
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
        ))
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
        ))
        .child(stat_card(
            "insight-switches",
            t(lang, "insights.switches"),
            ins.switches.to_string(),
            None,
            p.accent_2,
            p,
        ))
        .child(stat_card(
            "insight-night",
            t(lang, "insights.night"),
            format_duration(Some(ins.night_total.max(0))),
            None,
            p.info,
            p,
        ))
        .child(stat_card(
            "insight-away",
            t(lang, "insights.away"),
            format_duration(Some(ins.away_total.max(0))),
            None,
            p.accent_2,
            p,
        ));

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
                .child(goal_cards(s, p, lang))
                .child(limit_streak_cards(s, p, lang))
                .child(review_note_card(s, p, lang)),
        )
}
