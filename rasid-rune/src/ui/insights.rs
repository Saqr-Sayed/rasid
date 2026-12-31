use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rune::{Color, Direction, El, GrowthSpec, ScrollSpec, col, el, row, text};

use super::common;
use crate::i18n::{category_label, num, t, t_count, tf, tf_count, Lang};
use crate::logic::dates;
use crate::logic::format::{event_duration, format_duration_lang};
use crate::theme::Palette;
use crate::{SettingsTab, State, View};

fn open_goals_tab(s: &mut State) {
    s.settings_tab = SettingsTab::Goals;
    s.switch_view(View::Settings);
}

fn open_settings_tab(s: &mut State) {
    s.settings_tab = SettingsTab::General;
    s.switch_view(View::Settings);
}

fn share_of(secs: i64, total: i64) -> f32 {
    if total <= 0 || secs <= 0 {
        0.0
    } else {
        (secs as f32 / total as f32).clamp(0.0, 1.0)
    }
}

fn percent_text(secs: i64, total: i64) -> String {
    format!("{}%", (share_of(secs, total) * 100.0).round() as i64)
}

fn progress_bar(key: &str, frac: f32, accent: Color, p: Palette) -> El {
    el()
        .key(format!("{key}-track"))
        .w_full()
        .h(6.0)
        .radius(3.0)
        .fill(p.track)
        .child(
            el()
                .key(format!("{key}-fill"))
                .w_frac(frac.clamp(0.0, 1.0))
                .h(6.0)
                .radius(3.0)
                .fill(accent),
        )
}

fn card_title(title: &str, accent: Color, p: Palette) -> El {
    row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(el().size(8.0, 8.0).radius(4.0).fill(accent))
        .child(
            text(title.to_string())
                .font(common::style(12.5, 700.0))
                .color(p.ink_muted)
                .grow(1.0)
                .truncate(),
        )
}

fn share_card(
    key: &'static str,
    title: String,
    name: String,
    duration: String,
    secs: i64,
    week_total: i64,
    accent: Color,
    p: Palette,
) -> El {
    let frac = share_of(secs, week_total);
    let top = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(el().size(8.0, 8.0).radius(4.0).fill(accent))
        .child(
            text(title)
                .font(common::style(12.5, 700.0))
                .color(p.ink_muted)
                .grow(1.0)
                .truncate(),
        )
        .child(el().key(format!("{key}-share")).child(
            text(percent_text(secs, week_total))
                .font(common::style(12.5, 800.0))
                .color(accent),
        ));
    col()
        .key(key)
        .min_h(104.0)
        .grow(1.0)
        .min_w(0.0)
        .padding(16.0)
        .radius(14.0)
        .fill(p.surface_soft.alpha(0.55))
        .border(1.0, p.border)
        .gap(7.0)
        .child(top)
        .child(
            text(name)
                .font(common::style(20.0, 800.0))
                .color(p.ink)
                .truncate(),
        )
        .child(
            text(duration)
                .font(common::style(12.5, 700.0))
                .color(p.ink_muted),
        )
        .child(progress_bar(key, frac, accent, p))
}

fn compact_card(
    key: &'static str,
    title: String,
    value: String,
    accent: Color,
    p: Palette,
    extra: El,
) -> El {
    col()
        .key(key)
        .min_h(98.0)
        .grow(1.0)
        .min_w(0.0)
        .padding(15.0)
        .radius(14.0)
        .fill(p.surface_soft.alpha(0.55))
        .border(1.0, p.border)
        .gap(7.0)
        .child(card_title(&title, accent, p))
        .child(text(value).font(common::style(22.0, 800.0)).color(p.ink))
        .child(extra)
}

fn wide_card(
    key: &'static str,
    title: String,
    duration: String,
    secs: i64,
    week_total: i64,
    accent: Color,
    p: Palette,
) -> El {
    let frac = share_of(secs, week_total);
    let top = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(el().size(8.0, 8.0).radius(4.0).fill(accent))
        .child(
            text(title)
                .font(common::style(12.5, 700.0))
                .color(p.ink_muted)
                .grow(1.0)
                .truncate(),
        )
        .child(el().key(format!("{key}-share")).child(
            text(percent_text(secs, week_total))
                .font(common::style(13.0, 800.0))
                .color(accent),
        ));
    col()
        .key(key)
        .min_h(96.0)
        .grow(1.0)
        .min_w(0.0)
        .padding(16.0)
        .radius(14.0)
        .fill(p.surface_soft.alpha(0.55))
        .border(1.0, p.border)
        .gap(8.0)
        .child(top)
        .child(text(duration).font(common::style(24.0, 800.0)).color(p.ink))
        .child(progress_bar(key, frac, accent, p))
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
                .font(common::style(12.0, 600.0))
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
            .font(common::style(12.0, 600.0))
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
    let mut rows = col()
        .w_full()
        .gap(4.0)
        .role("img")
        .label(t(lang, "insights.heatmap"));
    for d in 0..7u32 {
        let mut row_cells = row().w_full().dir(Direction::Ltr).gap(3.0).center_y();
        row_cells = row_cells.child(
            text(t(lang, &format!("weekdays.short.{d}")))
                .font(common::style(12.0, 700.0))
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
            row_cells = row_cells.child(
                el()
                    .key(format!("heat-{d}-{h}"))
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
                        .font(common::style(12.0, 600.0))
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
        return col_goals
            .child(
                text(t(lang, "insights.noGoals"))
                    .key("insights-no-goals")
                    .font(common::style(12.5, 500.0))
                    .color(p.ink_muted),
            )
            .child(
                common::text_button(
                    "insights-no-goals-add",
                    &t(lang, "settings.goals.add"),
                    p,
                    false,
                )
                .on_press(open_goals_tab),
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
                            .font(common::style(12.0, 700.0))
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
                            .font(common::style(12.0, 600.0))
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
                        .font(common::style(12.0, 600.0))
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
                .scroll_edge_fade(18.0)
                .scroll_margin(18.0)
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
            .grow(1.0)
            .center()
            .child(
                text("…")
                    .font(common::style(18.0, 600.0))
                    .color(p.ink_muted),
            );
    };
    if ins.week_total == 0 && ins.prev_week_total == 0 {
        let hero = col()
            .key("insights-empty-hero")
            .w_full()
            .center()
            .padding(24.0)
            .gap(10.0)
            .radius(14.0)
            .fill(p.surface_soft.alpha(0.45))
            .border(1.0, p.border)
            .child(
                el()
                    .size(52.0, 52.0)
                    .radius(26.0)
                    .fill(p.accent.alpha(0.10))
                    .border(1.0, p.accent.alpha(0.25))
                    .center()
                    .child(
                        text("✦")
                            .font(common::style(20.0, 700.0))
                            .color(p.accent),
                    ),
            )
            .child(
                text(t(lang, "insights.empty"))
                    .key("insights-empty-text")
                    .font(common::style(14.0, 600.0))
                    .color(p.ink_muted)
                    .wrap(),
            )
            .child(
                row()
                    .key("insights-empty-actions")
                    .gap(8.0)
                    .center_y()
                    .child(
                        common::primary_button(
                            "insights-add-goal",
                            &t(lang, "settings.goals.add"),
                            p,
                        )
                        .on_press(open_goals_tab),
                    )
                    .child(
                        common::text_button(
                            "insights-open-settings",
                            &t(lang, "settings.title"),
                            p,
                            false,
                        )
                        .on_press(open_settings_tab),
                    ),
            );
        return common::panel(p)
            .key("insights-page")
            .grow(1.0)
            .min_h(0.0)
            .padding(20.0)
            .gap(16.0)
            .child(
                col()
                    .key("insights-empty-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .scroll_edge_fade(18.0)
                    .scroll_margin(18.0)
                    .gap(14.0)
                    .padding(4.0)
                    .child(hero)
                    .child(goal_cards(s, p, lang))
                    .child(limit_streak_cards(s, p, lang))
                    .child(review_note_card(s, p, lang)),
            );
    }

    let week_total = ins.week_total.max(0);
    let prev_total = ins.prev_week_total.max(0);
    let delta = ins.week_total - ins.prev_week_total;
    let delta_text = if ins.prev_week_total == 0 {
        t(lang, "insights.noPrev")
    } else if delta == 0 {
        format_duration_lang(lang, Some(prev_total))
    } else {
        let diff = format_duration_lang(lang, Some(delta.abs()));
        let key = if delta > 0 {
            "insights.deltaUp"
        } else {
            "insights.deltaDown"
        };
        tf(lang, key, &[("d", &diff)])
    };
    let delta_color = if ins.prev_week_total == 0 || delta == 0 {
        p.ink_muted
    } else if delta > 0 {
        p.accent_2
    } else {
        p.positive
    };
    let elapsed_days = dates::elapsed_week_days_for(s.snapshot.now, crate::i18n::week_start_dow(lang)).max(1);
    let daily_avg = format_duration_lang(lang, Some(week_total / elapsed_days));
    let prev_text = if ins.prev_week_total > 0 {
        format_duration_lang(lang, Some(prev_total))
    } else {
        t(lang, "insights.none")
    };
    let hero = row()
        .key("insight-total")
        .w_full()
        .center_y()
        .gap(16.0)
        .padding(18.0)
        .radius(16.0)
        .fill(p.surface_soft.alpha(0.55))
        .border(1.0, p.border)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(t(lang, "insights.total"))
                        .font(common::style(13.0, 700.0))
                        .color(p.ink_muted),
                )
                .child(
                    text(format_duration_lang(lang, Some(week_total)))
                        .font(common::style(34.0, 900.0))
                        .color(p.ink),
                )
                .child(
                    row()
                        .key("insight-daily-average")
                        .center_y()
                        .gap(6.0)
                        .child(
                            text(t(lang, "insights.dailyAvg"))
                                .font(common::style(12.0, 600.0))
                                .color(p.ink_muted),
                        )
                        .child(
                            text(daily_avg)
                                .font(common::style(12.5, 700.0))
                                .color(p.ink),
                        ),
                ),
        )
        .child(
            col()
                .gap(8.0)
                .items_end()
                .child(
                    row()
                        .key("insight-delta")
                        .center_y()
                        .px(10.0)
                        .py(6.0)
                        .radius(999.0)
                        .fill(delta_color.alpha(0.14))
                        .border(1.0, delta_color.alpha(0.32))
                        .child(
                            text(delta_text)
                                .font(common::style(12.5, 700.0))
                                .color(delta_color),
                        ),
                )
                .child(
                    row()
                        .key("insight-prev-week")
                        .center_y()
                        .gap(6.0)
                        .child(
                            text(t(lang, "insights.prevWeek"))
                                .font(common::style(12.0, 600.0))
                                .color(p.ink_muted),
                        )
                        .child(
                            text(prev_text)
                                .font(common::style(12.5, 700.0))
                                .color(p.ink),
                        ),
                ),
        );

    let (app_name, app_duration) = option_value(&ins.top_app, lang);
    let app_secs = ins.top_app.as_ref().map(|(_, secs)| *secs).unwrap_or(0);
    let (site_name, site_duration) = option_value(&ins.top_site, lang);
    let site_secs = ins.top_site.as_ref().map(|(_, secs)| *secs).unwrap_or(0);
    let cat_name = ins
        .top_category
        .as_ref()
        .map(|(cat, _)| category_label(lang, cat).to_string())
        .unwrap_or_else(|| t(lang, "insights.none"));
    let cat_secs = ins
        .top_category
        .as_ref()
        .map(|(_, secs)| *secs)
        .unwrap_or(0);
    let primary = row()
        .w_full()
        .gap(12.0)
        .child(share_card(
            "insight-top-app",
            t(lang, "insights.topApp"),
            app_name,
            app_duration.unwrap_or_else(|| t(lang, "insights.none")),
            app_secs,
            week_total,
            p.accent,
            p,
        ))
        .child(share_card(
            "insight-top-site",
            t(lang, "insights.topSite"),
            site_name,
            site_duration.unwrap_or_else(|| t(lang, "insights.none")),
            site_secs,
            week_total,
            p.accent_2,
            p,
        ))
        .child(share_card(
            "insight-top-category",
            t(lang, "insights.topCategory"),
            cat_name,
            ins.top_category
                .as_ref()
                .and_then(|_| option_value(&ins.top_category, lang).1)
                .unwrap_or_else(|| t(lang, "insights.none")),
            cat_secs,
            week_total,
            p.positive,
            p,
        ));

    let mut dots = row().key("insight-active-days-dots").gap(4.0).center_y();
    for day in 0..7 {
        dots = dots.child(
            el().size(8.0, 8.0).radius(4.0).fill(if day < ins.active_days {
                p.info
            } else {
                p.track
            }),
        );
    }
    let active_extra = col()
        .w_full()
        .gap(6.0)
        .child(
            text(t(lang, "insights.outOfSeven"))
                .font(common::style(12.0, 600.0))
                .color(p.ink_muted),
        )
        .child(dots);

    let peak_text = ins
        .peak_hour
        .map(|h| format!("{h:02}:00"))
        .unwrap_or_else(|| t(lang, "insights.none"));
    let mut hourly = [0i64; 24];
    for day in 0..7 {
        for hour in 0..24 {
            hourly[hour] += ins.heatmap[day][hour].max(0);
        }
    }
    let max_hour = hourly.iter().copied().max().unwrap_or(0).max(1);
    let mut bars = row()
        .key("insight-peak-bars")
        .w_full()
        .h(28.0)
        .dir(Direction::Ltr)
        .gap(2.0)
        .items_end();
    for (hour, total) in hourly.iter().enumerate() {
        let height = if *total > 0 {
            (3.0 + 25.0 * *total as f32 / max_hour as f32).clamp(3.0, 28.0)
        } else {
            3.0
        };
        let fill = if ins.peak_hour == Some(hour as u32) {
            p.info
        } else {
            p.info.alpha(0.30)
        };
        bars = bars.child(
            el()
                .key(format!("insight-peak-bar-{hour}"))
                .grow(1.0)
                .h(height)
                .radius(2.0)
                .fill(fill),
        );
    }

    let (longest_label, longest_duration) = option_value(&ins.longest_block, lang);
    let longest_secs = ins
        .longest_block
        .as_ref()
        .map(|(_, secs)| *secs)
        .unwrap_or(0);
    let longest_extra = col()
        .w_full()
        .gap(6.0)
        .child(
            text(longest_label)
                .font(common::style(12.0, 600.0))
                .color(p.ink_muted)
                .truncate(),
        )
        .child(progress_bar(
            "insight-longest",
            share_of(longest_secs, week_total),
            p.accent,
            p,
        ));

    let per_day_num = num(lang, ((ins.switches as f32) / elapsed_days as f32).round() as i64);
    let per_day_text = tf(lang, "insights.perDayValue", &[("n", &per_day_num)]);
    let compact = row()
        .w_full()
        .gap(12.0)
        .child(compact_card(
            "insight-active-days",
            t(lang, "insights.activeDays"),
            num(lang, ins.active_days as i64),
            p.info,
            p,
            active_extra,
        ))
        .child(compact_card(
            "insight-peak-hour",
            t(lang, "insights.peakHour"),
            peak_text,
            p.info,
            p,
            bars,
        ))
        .child(compact_card(
            "insight-longest-block",
            t(lang, "insights.longestBlock"),
            longest_duration.unwrap_or_else(|| t(lang, "insights.none")),
            p.accent,
            p,
            longest_extra,
        ))
        .child(compact_card(
            "insight-switches",
            t(lang, "insights.switches"),
            num(lang, ins.switches as i64),
            p.accent_2,
            p,
            text(per_day_text)
                .font(common::style(12.0, 600.0))
                .color(p.ink_muted),
        ));

    let night = ins.night_total.max(0);
    let away = ins.away_total.max(0);
    let wide = row()
        .w_full()
        .gap(12.0)
        .child(wide_card(
            "insight-night",
            t(lang, "insights.night"),
            format_duration_lang(lang, Some(night)),
            night,
            week_total,
            p.info,
            p,
        ))
        .child(wide_card(
            "insight-away",
            t(lang, "insights.away"),
            format_duration_lang(lang, Some(away)),
            away,
            week_total,
            p.accent_2,
            p,
        ));

    let grid = col()
        .key("insights-grid")
        .w_full()
        .gap(12.0)
        .child(primary)
        .child(compact)
        .child(wide);

    common::panel(p)
        .key("insights-page")
        .grow(1.0)
        .min_h(0.0)
        .padding(20.0)
        .gap(16.0)
        .child(
            col()
                .key("insights-page-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .scroll_edge_fade(18.0)
                .scroll_margin(18.0)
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
