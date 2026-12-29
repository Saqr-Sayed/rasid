use rune::{Cursor, Direction, El, FileDialogOptions, ScrollSpec, col, el, row, text, Tx};

use super::common;
use crate::data::Command;
use crate::i18n::{category_label, num, t, t_count, tf, tf_count, Lang};
use crate::logic::limits::{format_time_minute, parse_time_minute};
use crate::theme::{parse_hex, Palette};
use crate::{ListsTab, SettingsTab, State};

fn section(key: &'static str, p: Palette, title: String, children: Vec<El>) -> El {
    let mut c = col()
        .key(key)
        .w_full()
        .padding(20.0)
        .gap(12.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .radius(14.0)
        .shadow(1.0, 2.0, p.shadow)
        .shadow(2.0, 4.0, p.shadow)
        .child(
            text(title)
                .key(format!("{key}-title"))
                .font(common::style(17.0, 900.0))
                .color(p.ink),
        );
    for child in children {
        c = c.child(child);
    }
    c
}

fn segmented(
    key_prefix: &str,
    options: &[(&str, String)],
    active_value: &str,
    p: Palette,
) -> El {
    let mut group = row()
        .gap(2.0)
        .padding(4.0)
        .radius(999.0)
        .fill(p.surface_soft)
        .center_y();
    let prefix_owned = key_prefix.to_string();
    for (value, label) in options {
        let active = *value == active_value;
        let key = format!("{key_prefix}-{value}");
        let value_owned = value.to_string();
        let prefix = prefix_owned.clone();
        group = group.child(
            common::pill(key.clone(), label, active, p).on_press(move |s: &mut State| {
                if prefix.starts_with("lang") {
                    s.set_lang(&value_owned);
                } else if prefix.starts_with("summary") {
                    s.set_summary_frequency(&value_owned);
                } else {
                    s.set_theme(&value_owned);
                }
            }),
        );
    }
    group
}

fn map_field(
    state: &State,
    map: MapKind,
    key: &str,
    placeholder: &str,
    p: Palette,
    width: Option<f32>,
) -> El {
    let stored = match map {
        MapKind::Cat => state.cat_edits.get(key),
        MapKind::Member => state.member_edits.get(key),
        MapKind::Row => state.row_edits.get(key),
    };
    let value = stored.cloned().unwrap_or_default();
    let k = key.to_string();
    let mut f = common::field(&value, p, 34.0)
        .key(key.to_string())
        .label(placeholder.to_string())
        .placeholder(placeholder.to_string(), p.ink_muted)
        .on_edit(move |s: &mut State| match map {
            MapKind::Cat => s.cat_edits.entry(k.clone()).or_default(),
            MapKind::Member => s.member_edits.entry(k.clone()).or_default(),
            MapKind::Row => s.row_edits.entry(k.clone()).or_default(),
        });
    if let Some(w) = width {
        f = f.w(w).shrink();
    } else {
        f = f.grow(1.0).min_w(120.0);
    }
    f
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MapKind {
    Cat,
    Member,
    Row,
}

fn save_cat_rename(s: &mut State, id: i64) {
    let key = format!("cat-rename-{id}");
    let name = s
        .cat_edits
        .get(&key)
        .map(|e| e.text.trim().to_string())
        .unwrap_or_default();
    if name.is_empty() {
        return;
    }
    s.cat_edits.remove(&key);
    s.mutate(Command::RenameCategory(id, name));
    s.refresh();
}

fn save_cat_color(s: &mut State, id: i64) {
    let key = format!("cat-color-{id}");
    let color = s
        .cat_edits
        .get(&key)
        .map(|e| e.text.trim().to_string())
        .unwrap_or_default();
    if parse_hex(&color).is_none() {
        return;
    }
    s.cat_edits.remove(&key);
    s.mutate(Command::RecolorCategory(id, color));
    s.refresh();
}

fn add_category(s: &mut State) {
    let name = s.add_cat_name.text.trim().to_string();
    if name.is_empty() {
        return;
    }
    let color = s.add_cat_color.text.trim().to_string();
    let color = if parse_hex(&color).is_some() {
        color
    } else {
        "#8c8199".to_string()
    };
    s.add_cat_name.replace_text("");
    s.add_cat_color.replace_text("");
    s.mutate(Command::AddCategory(name, color));
    s.refresh();
}

fn add_member(s: &mut State, id: i64) {
    let key = format!("member-target-{id}");
    let target = s
        .member_edits
        .get(&key)
        .map(|e| e.text.trim().to_string())
        .unwrap_or_default();
    if target.is_empty() {
        return;
    }
    let kind = if s.member_site.contains(&id.to_string()) {
        "site"
    } else {
        "app"
    };
    s.member_edits.remove(&key);
    s.mutate(Command::AddMember(id, kind.to_string(), target));
    s.refresh();
}

fn rename_row(s: &mut State, kind: &str, target: &str) {
    let key = format!("list-rename-{kind}-{target}");
    let name = s
        .row_edits
        .get(&key)
        .map(|e| e.text.trim().to_string())
        .unwrap_or_default();
    if name.is_empty() {
        return;
    }
    s.row_edits.remove(&key);
    if kind == "app" {
        s.mutate(Command::RenameApp(target.to_string(), name));
    } else {
        s.mutate(Command::RenameSite(target.to_string(), name));
    }
    s.refresh();
}

fn set_limit_row(s: &mut State, kind: &str, target: &str) {
    let key = format!("list-limit-{kind}-{target}");
    let mins: Option<i64> = s
        .row_edits
        .get(&key)
        .and_then(|e| e.text.trim().parse::<i64>().ok())
        .filter(|m| *m > 0);
    let Some(mins) = mins else {
        return;
    };
    s.row_edits.remove(&key);
    s.mutate(Command::SetLimit(
        target.to_string(),
        kind.to_string(),
        mins,
    ));
    s.refresh();
}

fn categorize_row(s: &mut State, kind: &str, target: &str) {
    let key = format!("list-cat-{kind}-{target}");
    let name = s
        .row_edits
        .get(&key)
        .map(|e| e.text.trim().to_string())
        .unwrap_or_default();
    if name.is_empty() {
        return;
    }
    let lang = s.lang();
    let id = s
        .snapshot
        .categories
        .iter()
        .find(|c| {
            c.name == name
                || (c.is_builtin == 1 && category_label(lang, &c.name) == name)
        })
        .map(|c| c.id);
    let Some(id) = id else {
        return;
    };
    s.row_edits.remove(&key);
    s.mutate(Command::AddMember(id, kind.to_string(), target.to_string()));
    s.refresh();
}

fn has_override(s: &State, kind: &str, target: &str) -> bool {
    if kind == "app" {
        s.snapshot.name_overrides.iter().any(|(a, _)| a == target)
    } else {
        s.snapshot.site_overrides.iter().any(|(a, _)| a == target)
    }
}

fn used_minutes(s: &State, kind: &str, target: &str) -> i64 {
    let key = match kind {
        "app" => format!("app:{target}"),
        "site" => format!("site:{}", target.to_lowercase()),
        "category" => format!("category:{target}"),
        _ => return 0,
    };
    let secs = s.snapshot.usage.get(&key).copied().unwrap_or(0);
    (secs + 30) / 60
}


fn read_schedule_time(s: &State, key: &str, fallback: i64) -> Option<i64> {
    match s.row_edits.get(key).map(|e| e.text.trim().to_string()) {
        None => Some(fallback),
        Some(raw) if raw.is_empty() => Some(fallback),
        Some(raw) => parse_time_minute(&raw),
    }
}

fn save_schedule_row(s: &mut State, kind: &str, target: &str, tag: &str) {
    let Some(rule) = s.limit_rule_for(kind, target).cloned() else { return };
    let start_key = format!("sched-start-{tag}");
    let end_key = format!("sched-end-{tag}");
    let Some(start) = read_schedule_time(s, &start_key, rule.start_minute) else { return };
    let Some(end) = read_schedule_time(s, &end_key, rule.end_minute) else { return };
    s.row_edits.remove(&start_key);
    s.row_edits.remove(&end_key);
    s.update_limit_schedule(kind, target, start, end, rule.days_mask);
}

fn schedule_editor(
    s: &State,
    p: Palette,
    lang: Lang,
    kind: &str,
    target: &str,
    tag: &str,
) -> Option<El> {
    let rule = s.limit_rule_for(kind, target)?.clone();
    let start_key = format!("sched-start-{tag}");
    let end_key = format!("sched-end-{tag}");
    let mut days = row().key(format!("sched-days-{tag}")).w_full().flex_wrap().gap(4.0).center_y();
    for d in 0..7u32 {
        let label = t(lang, &format!("weekdays.short.{d}"));
        let active = rule.applies_dow(d);
        let kind_c = kind.to_string();
        let target_c = target.to_string();
        days = days.child(
            el()
                .key(format!("sched-day-{tag}-{d}"))
                .role("button")
                .label(label.clone())
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .grow(1.0)
                .center()
                .py(7.0)
                .radius(999.0)
                .fill(if active { p.accent.alpha(0.16) } else { p.surface_soft })
                .border(1.0, if active { p.accent.alpha(0.5) } else { p.border })
                .hover_fill(if active { p.accent.alpha(0.22) } else { p.surface_soft.alpha(0.8) })
                .on_press(move |s: &mut State| {
                    let Some(rule) = s.limit_rule_for(&kind_c, &target_c).cloned() else {
                        return;
                    };
                    s.update_limit_schedule(
                        &kind_c,
                        &target_c,
                        rule.start_minute,
                        rule.end_minute,
                        rule.days_mask ^ (1i64 << d),
                    );
                })
                .child(
                    text(label)
                        .font(common::style(12.0, 700.0))
                        .color(if active { p.accent } else { p.ink_muted }),
                ),
        );
    }
    let range_label = tf(
        lang,
        "settings.limits.schedule",
        &[
            ("start", &format_time_minute(rule.start_minute)),
            ("end", &format_time_minute(rule.end_minute)),
        ],
    );
    let save_kind = kind.to_string();
    let save_target = target.to_string();
    let save_tag = tag.to_string();
    Some(
        col()
            .key(format!("sched-editor-{tag}"))
            .w_full()
            .padding(10.0)
            .gap(6.0)
            .radius(10.0)
            .fill(p.surface)
            .border(1.0, p.border)
            .child(
                text(range_label)
                    .font(common::style(12.0, 700.0))
                    .color(p.ink_muted)
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .center_y()
                    .gap(6.0)
                    .child(
                        map_field(
                            s,
                            MapKind::Row,
                            &start_key,
                            &t(lang, "settings.limits.start"),
                            p,
                            Some(84.0),
                        )
                        .placeholder(format_time_minute(rule.start_minute), p.ink_muted),
                    )
                    .child(
                        map_field(
                            s,
                            MapKind::Row,
                            &end_key,
                            &t(lang, "settings.limits.end"),
                            p,
                            Some(84.0),
                        )
                        .placeholder(format_time_minute(rule.end_minute), p.ink_muted),
                    )
                    .child(
                        common::text_button(
                            format!("sched-save-{tag}"),
                            &t(lang, "settings.limits.saveSchedule"),
                            p,
                            false,
                        )
                        .on_press(move |s: &mut State| {
                            save_schedule_row(s, &save_kind, &save_target, &save_tag)
                        }),
                    ),
            )
            .child(days),
    )
}

fn destructive_button(
    key: String,
    label: &str,
    p: Palette,
    lang: Lang,
    armed: bool,
    on_confirm: impl Fn(&mut State) + Clone + 'static,
) -> El {
    if armed {
        let cancel_key = key.clone();
        let confirm = common::text_button(
            format!("{key}-confirm"),
            &t(lang, "settings.confirm"),
            p,
            true,
        )
        .on_press(move |s: &mut State| {
            s.pending_confirm = None;
            on_confirm(s);
        });
        let cancel = common::text_button(format!("{key}-cancel"), &t(lang, "settings.cancel"), p, false)
            .on_press(move |s: &mut State| {
                if s.pending_confirm.as_deref() == Some(cancel_key.as_str()) {
                    s.pending_confirm = None;
                }
            });
        row()
            .key(format!("{key}-prompt"))
            .gap(4.0)
            .center_y()
            .child(confirm)
            .child(cancel)
    } else {
        let arm_key = key.clone();
        common::text_button(key, label, p, true)
            .on_press(move |s: &mut State| s.pending_confirm = Some(arm_key.clone()))
    }
}

fn goals_section(s: &State, p: Palette, lang: Lang) -> El {
    let mut children = vec![
        text(t(lang, "settings.goals.hint"))
            .key("goals-hint")
            .font(common::style(12.5, 500.0))
            .color(p.ink_muted)
            .wrap(),
    ];
    let mut kind_row = row().gap(2.0).padding(4.0).radius(999.0).fill(p.surface_soft).center_y();
    for kind in ["app", "category", "site"] {
        let label = t(lang, &format!("settings.goals.kind.{kind}"));
        let active = s.goal_kind == kind;
        let kind_owned = kind.to_string();
        kind_row = kind_row.child(
            common::pill(format!("goal-kind-{kind}"), &label, active, p).on_press(
                move |s: &mut State| s.goal_kind = kind_owned.clone(),
            ),
        );
    }
    let mut dir_row = row().gap(2.0).padding(4.0).radius(999.0).fill(p.surface_soft).center_y();
    for dir in ["max", "min"] {
        let label = t(lang, &format!("settings.goals.direction.{dir}"));
        let active = s.goal_direction == dir;
        let dir_owned = dir.to_string();
        dir_row = dir_row.child(
            common::pill(format!("goal-dir-{dir}"), &label, active, p).on_press(
                move |s: &mut State| s.goal_direction = dir_owned.clone(),
            ),
        );
    }
    let add_row = row()
        .key("goal-add-row")
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(8.0)
        .child(
            common::field(&s.goal_target, p, 34.0)
                .key("goal-add-target")
                .label(t(lang, "settings.goals.targetPlaceholder"))
                .placeholder(t(lang, "settings.goals.targetPlaceholder"), p.ink_muted)
                .on_edit(|s: &mut State| &mut s.goal_target)
                .w(180.0)
                .shrink(),
        )
        .child(kind_row)
        .child(
            common::field(&s.goal_minutes, p, 34.0)
                .key("goal-add-minutes")
                .label(t(lang, "settings.goals.minutesPlaceholder"))
                .placeholder(t(lang, "settings.goals.minutesPlaceholder"), p.ink_muted)
                .on_edit(|s: &mut State| &mut s.goal_minutes)
                .w(110.0)
                .shrink(),
        )
        .child(dir_row)
        .child(
            common::primary_button("goal-add", &t(lang, "settings.goals.add"), p)
                .on_press(|s: &mut State| s.add_goal()),
        );
    children.push(add_row);

    if s.snapshot.goals.is_empty() {
        children.push(
            text(t(lang, "settings.goals.empty"))
                .key("goals-empty")
                .font(common::style(12.5, 500.0))
                .color(p.ink_muted),
        );
    } else {
        for goal in &s.snapshot.goals {
            let key = goal.key();
            let label = if goal.kind == "category" {
                category_label(lang, &goal.target)
            } else {
                s.snapshot
                    .goal_progress
                    .iter()
                    .find(|gp| gp.goal.key() == key)
                    .map(|gp| gp.label.clone())
                    .unwrap_or_else(|| goal.target.clone())
            };
            let kind_label = t(lang, &format!("settings.goals.kind.{}", goal.kind));
            let dir_label = t(lang, &format!("settings.goals.direction.{}", goal.direction));
            let summary = tf_count(
                lang,
                "settings.goals.summary",
                goal.minutes,
                &[
                    ("kind", &kind_label),
                    ("target", &label),
                    ("minutes", &num(lang, goal.minutes)),
                    ("direction", &dir_label),
                ],
            );
            let target_c = goal.target.clone();
            let remove_key = format!("goal-remove-{key}");
            let armed = s.pending_confirm.as_deref() == Some(remove_key.as_str());
            children.push(
                row()
                    .key(format!("goal-row-{key}"))
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .padding(8.0)
                    .radius(10.0)
                    .fill(p.surface_soft.alpha(0.4))
                    .child(
                        text(summary)
                            .font(common::style(13.0, 600.0))
                            .color(p.ink)
                            .grow(1.0)
                            .wrap(),
                    )
                    .child(destructive_button(
                        remove_key,
                        &t(lang, "settings.goals.remove"),
                        p,
                        lang,
                        armed,
                        move |s: &mut State| s.remove_goal(&target_c),
                    )),
            );
        }
    }
    section("settings-goals", p, t(lang, "settings.section.goals"), children)
}

fn categories_section(s: &State, p: Palette, lang: Lang, dark: bool) -> El {
    let mut children = vec![
        text(t(lang, "settings.categories.hint"))
            .key("cat-hint")
            .font(common::style(12.5, 500.0))
            .color(p.ink_muted)
            .wrap(),
        text(t(lang, "settings.categories.reclassifyNotice"))
            .key("cat-notice")
            .font(common::style(12.5, 700.0))
            .color(p.danger)
            .wrap(),
    ];

    let add_row = row()
        .key("cat-add-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            common::field(&s.add_cat_name, p, 34.0)
                .key("cat-add-name")
                .label(t(lang, "settings.categories.name"))
                .placeholder(t(lang, "settings.categories.name"), p.ink_muted)
                .on_edit(|s: &mut State| &mut s.add_cat_name)
                .grow(1.0)
                .min_w(140.0),
        )
        .child(
            common::field(&s.add_cat_color, p, 34.0)
                .key("cat-add-color")
                .label(t(lang, "settings.categories.color"))
                .dir(Direction::Ltr)
                .placeholder("#8c8199", p.ink_muted)
                .on_edit(|s: &mut State| &mut s.add_cat_color)
                .w(110.0)
                .shrink(),
        )
        .child(
            common::primary_button("cat-add", &t(lang, "settings.categories.new"), p)
                .on_press(add_category),
        );
    children.push(add_row);

    let mut field_row = row().gap(2.0).padding(4.0).radius(999.0).fill(p.surface_soft).center_y();
    for field in ["app", "site", "title"] {
        let label = t(lang, &format!("settings.rules.field.{field}"));
        let active = s.rule_field == field;
        let field_owned = field.to_string();
        field_row = field_row.child(
            common::pill(format!("rule-field-{field}"), &label, active, p).on_press(
                move |s: &mut State| s.rule_field = field_owned.clone(),
            ),
        );
    }
    let rules_editor = col()
        .key("settings-rules")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(12.0)
        .fill(p.surface_soft.alpha(0.35))
        .child(
            text(t(lang, "settings.rules.title"))
                .font(common::style(14.0, 800.0))
                .color(p.ink),
        )
        .child(
            text(t(lang, "settings.rules.hint"))
                .font(common::style(12.0, 500.0))
                .color(p.ink_muted)
                .wrap(),
        )
        .child(
            row()
                .key("rule-add-row")
                .w_full()
                .flex_wrap()
                .center_y()
                .gap(6.0)
                .child(
                    common::field(&s.rule_category, p, 34.0)
                        .key("rule-category")
                        .label(t(lang, "settings.rules.categoryPlaceholder"))
                        .placeholder(t(lang, "settings.rules.categoryPlaceholder"), p.ink_muted)
                        .on_edit(|s: &mut State| &mut s.rule_category)
                        .w(140.0)
                        .shrink(),
                )
                .child(field_row)
                .child(
                    common::field(&s.rule_pattern, p, 34.0)
                        .key("rule-pattern")
                        .label(t(lang, "settings.rules.patternPlaceholder"))
                        .placeholder(t(lang, "settings.rules.patternPlaceholder"), p.ink_muted)
                        .on_edit(|s: &mut State| &mut s.rule_pattern)
                        .w(180.0)
                        .shrink(),
                )
                .child(
                    common::pill("rule-regex", &t(lang, "settings.rules.regex"), s.rule_regex, p)
                        .on_press(|s: &mut State| s.rule_regex = !s.rule_regex),
                )
                .child(
                    common::field(&s.rule_priority, p, 34.0)
                        .key("rule-priority")
                        .label(t(lang, "settings.rules.priorityPlaceholder"))
                        .placeholder("0", p.ink_muted)
                        .on_edit(|s: &mut State| &mut s.rule_priority)
                        .w(76.0)
                        .shrink(),
                )
                .child(
                    common::primary_button("rule-add", &t(lang, "settings.rules.add"), p)
                        .on_press(|s: &mut State| s.add_category_rule()),
                ),
        );
    let mut rules_editor = rules_editor;
    if s.snapshot.category_rules.is_empty() {
        rules_editor = rules_editor.child(
            text(t(lang, "settings.rules.empty"))
                .key("rules-empty")
                .font(common::style(12.0, 500.0))
                .color(p.ink_muted),
        );
    } else {
        for (id, category, field, pattern, is_regex, priority) in &s.snapshot.category_rules {
            let summary = tf(
                lang,
                "settings.rules.summary",
                &[
                    ("category", category),
                    ("field", field),
                    ("pattern", pattern),
                    ("priority", &priority.to_string()),
                    ("mode", if *is_regex != 0 { "regex" } else { "keyword" }),
                ],
            );
            let id_c = *id;
            let remove_key = format!("rule-remove-{id}");
            let armed = s.pending_confirm.as_deref() == Some(remove_key.as_str());
            rules_editor = rules_editor.child(
                row()
                    .key(format!("rule-row-{id}"))
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .padding(6.0)
                    .radius(8.0)
                    .fill(p.surface)
                    .child(
                        text(summary)
                            .font(common::style(12.5, 600.0))
                            .color(p.ink)
                            .grow(1.0)
                            .wrap(),
                    )
                    .child(destructive_button(
                        remove_key,
                        &t(lang, "settings.rules.remove"),
                        p,
                        lang,
                        armed,
                        move |s: &mut State| s.remove_category_rule(id_c),
                    )),
            );
        }
    }
    children.push(rules_editor);

    if s.snapshot.categories.is_empty() {
        children.push(
            text(t(lang, "settings.categories.empty"))
                .key("cat-empty")
                .font(common::style(12.0, 500.0))
                .color(p.ink_muted),
        );
    }

    for c in &s.snapshot.categories {
        let id = c.id;
        let display_name = if c.is_builtin == 1 {
            category_label(lang, &c.name)
        } else {
            c.name.clone()
        };
        let swatch_color = s.category_custom_color(&c.name, dark);
        let effective_hex = swatch_color.hex()[..7].to_string();
        let swatch = el()
            .key(format!("cat-swatch-{id}"))
            .size(26.0, 26.0)
            .radius(8.0)
            .fill(swatch_color)
            .shrink();
        let rename_key = format!("cat-rename-{id}");
        let color_key = format!("cat-color-{id}");
        let rename_input = map_field(
            s,
            MapKind::Cat,
            &rename_key,
            &display_name,
            p,
            Some(160.0),
        )
        .on_submit(move |s: &mut State, _tx| save_cat_rename(s, id));
        let color_input = map_field(
            s,
            MapKind::Cat,
            &color_key,
            &effective_hex,
            p,
            Some(104.0),
        )
        .dir(Direction::Ltr)
        .on_submit(move |s: &mut State, _tx| save_cat_color(s, id));

        let members_count = s
            .snapshot
            .members
            .iter()
            .find(|(cid, _)| *cid == id)
            .map(|(_, m)| m.len())
            .unwrap_or(0);
        let open = s.open_members == Some(id);
        let mut top = row()
            .w_full()
            .center_y()
            .gap(10.0)
            .child(swatch)
            .child(
                text(display_name)
                    .font(common::style(14.0, 700.0))
                    .color(p.ink)
                    .w(140.0)
                    .shrink()
                    .truncate(),
            )
            .child(rename_input)
            .child(
                common::text_button(format!("cat-rename-save-{id}"), "✓", p, false)
                    .on_press(move |s: &mut State| save_cat_rename(s, id)),
            )
            .child(color_input)
            .child(
                common::text_button(format!("cat-color-save-{id}"), "✓", p, false)
                    .on_press(move |s: &mut State| save_cat_color(s, id)),
            )
            .child(el().grow(1.0))
            .child(
                common::text_button(
                    format!("cat-members-{id}"),
                    &format!("{} ({members_count})", t(lang, "settings.categories.members")),
                    p,
                    false,
                )
                .on_press(move |s: &mut State| {
                    s.open_members = if s.open_members == Some(id) { None } else { Some(id) };
                }),
            );
        if c.is_deletable == 1 {
            let del_key = format!("cat-del-{id}");
            let armed = s.pending_confirm.as_deref() == Some(del_key.as_str());
            top = top.child(destructive_button(
                del_key,
                &t(lang, "settings.categories.delete"),
                p,
                lang,
                armed,
                move |s: &mut State| {
                    s.mutate(Command::DeleteCategory(id));
                    s.refresh();
                },
            ));
        }

        let mut cat_col = col()
            .key(format!("cat-row-{id}"))
            .w_full()
            .padding(12.0)
            .gap(10.0)
            .radius(12.0)
            .fill(p.surface_soft.alpha(0.4))
            .child(top);

        let cat_name = c.name.clone();
        let limit_key = format!("list-limit-category-{cat_name}");
        let limit = s.limit_for("category", &cat_name);
        let used = used_minutes(s, "category", &cat_name);
        let mut limit_row = row()
            .w_full()
            .flex_wrap()
            .center_y()
            .gap(6.0)
            .child(
                map_field(
                    s,
                    MapKind::Row,
                    &limit_key,
                    &t(lang, "settings.categories.limitPlaceholder"),
                    p,
                    Some(100.0),
                )
                .key(format!("cat-limit-input-{id}")),
            )
            .child(
                common::text_button(
                    format!("cat-limit-save-{id}"),
                    &t(lang, "settings.categories.setLimit"),
                    p,
                    false,
                )
                .on_press({
                    let cat_name = cat_name.clone();
                    move |s: &mut State| set_limit_row(s, "category", &cat_name)
                }),
            );
        if let Some(max) = limit {
            limit_row = limit_row
                .child(
                    text(tf_count(
                        lang,
                        "settings.limits.used",
                        max,
                        &[("used", &num(lang, used)), ("max", &num(lang, max))],
                    ))
                    .font(common::style(12.5, if used > max { 700.0 } else { 500.0 }))
                    .color(if used > max { p.danger } else { p.ink_muted }),
                )
                .child(
                    common::text_button(
                        format!("cat-limit-clear-{id}"),
                        &t(lang, "settings.categories.clearLimit"),
                        p,
                        false,
                    )
                    .on_press({
                        let cat_name = cat_name.clone();
                        move |s: &mut State| {
                            s.mutate(Command::RemoveLimit(cat_name.clone()));
                            s.refresh();
                        }
                    }),
                );
        }
        cat_col = cat_col.child(limit_row);
        if let Some(editor) = schedule_editor(s, p, lang, "category", &cat_name, &format!("cat-{id}")) {
            cat_col = cat_col.child(editor);
        }

        if open {
            let mut member_panel = col()
                .key(format!("cat-member-panel-{id}"))
                .w_full()
                .padding(12.0)
                .gap(8.0)
                .radius(10.0)
                .fill(p.surface)
                .border(1.0, p.border);
            let members: Vec<(String, String)> = s
                .snapshot
                .members
                .iter()
                .find(|(cid, _)| *cid == id)
                .map(|(_, m)| m.clone())
                .unwrap_or_default();
            for (kind, target) in members {
                let kind_label = if kind == "site" {
                    t(lang, "settings.categories.kind.site")
                } else {
                    t(lang, "settings.categories.kind.app")
                };
                let target_show = target.clone();
                let kind_del = kind.clone();
                member_panel = member_panel.child(
                    row()
                        .key(format!("cat-member-{id}-{kind}-{target}"))
                        .w_full()
                        .center_y()
                        .gap(8.0)
                        .child(
                            el()
                                .px(6.0)
                                .py(2.0)
                                .radius(5.0)
                                .fill(p.surface_soft)
                                .child(
                                    text(kind_label)
                                        .font(common::style(11.5, 700.0))
                                        .color(p.ink_muted),
                                ),
                        )
                        .child(
                            text(target_show)
                                .font(common::style(13.0, 600.0))
                                .color(p.ink)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child({
                            let member_key = format!("cat-member-del-{id}-{kind}-{target}");
                            let armed = s.pending_confirm.as_deref() == Some(member_key.as_str());
                            destructive_button(
                                member_key,
                                "✕",
                                p,
                                lang,
                                armed,
                                move |s: &mut State| {
                                    s.mutate(Command::DeleteMember(kind_del.clone(), target.clone()));
                                    s.refresh();
                                },
                            )
                        }),
                );
            }

            let is_site = s.member_site.contains(&id.to_string());
            let member_key = format!("member-target-{id}");
            let add_member_row = row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    common::pill(
                        format!("member-kind-app-{id}"),
                        &t(lang, "settings.categories.kind.app"),
                        !is_site,
                        p,
                    )
                    .on_press(move |s: &mut State| {
                        s.member_site.remove(&id.to_string());
                    }),
                )
                .child(
                    common::pill(
                        format!("member-kind-site-{id}"),
                        &t(lang, "settings.categories.kind.site"),
                        is_site,
                        p,
                    )
                    .on_press(move |s: &mut State| {
                        s.member_site.insert(id.to_string());
                    }),
                )
                .child(map_field(
                    s,
                    MapKind::Member,
                    &member_key,
                    &t(lang, "settings.categories.placeholder.target"),
                    p,
                    None,
                ))
                .child(
                    common::primary_button(
                        format!("cat-member-add-{id}"),
                        &t(lang, "settings.categories.addMember"),
                        p,
                    )
                    .on_press(move |s: &mut State| add_member(s, id)),
                );
            member_panel = member_panel.child(add_member_row);
            cat_col = cat_col.child(member_panel);
        }
        children.push(cat_col);
    }

    section("settings-categories", p, t(lang, "settings.section.categories"), children)
}

fn list_row(
    s: &State,
    p: Palette,
    lang: Lang,
    kind: &str,
    target: &str,
    display: &str,
) -> El {
    let ignored = s.row_is_ignored(kind, target);
    let override_exists = has_override(s, kind, target);
    let limit = s.limit_for(kind, target);
    let used = used_minutes(s, kind, target);
    let target_owned = target.to_string();
    let display_owned = display.to_string();

    let mut top = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(target.to_string())
                .dir(Direction::Ltr)
                .font(common::style(11.5, 500.0))
                .color(p.ink_muted)
                .max_w(300.0)
                .truncate(),
        )
        .child(
            text(display.to_string())
                .font(common::style(14.0, 700.0))
                .color(p.ink)
                .grow(1.0)
                .truncate(),
        );
    if ignored {
        top = top.child(
            text(t(lang, "settings.lists.ignored"))
                .font(common::style(12.0, 700.0))
                .color(p.ink_muted),
        );
    }

    let rename_key = format!("list-rename-{kind}-{target}");
    let limit_key = format!("list-limit-{kind}-{target}");
    let cat_key = format!("list-cat-{kind}-{target}");

    let mut actions1 = row()
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(6.0)
        .child(map_field(
            s,
            MapKind::Row,
            &rename_key,
            &display_owned,
            p,
            Some(160.0),
        ))
        .child(
            common::text_button(
                format!("list-rename-save-{kind}-{target}"),
                &t(lang, "settings.lists.rename"),
                p,
                false,
            )
            .on_press({
                let kind = kind.to_string();
                let target = target_owned.clone();
                move |s: &mut State| rename_row(s, &kind, &target)
            }),
        );
    if override_exists {
        let kind_revert = kind.to_string();
        let target_revert = target_owned.clone();
        actions1 = actions1.child(
            common::text_button(
                format!("list-revert-{kind}-{target}"),
                &t(lang, "settings.lists.revert"),
                p,
                false,
            )
            .on_press(move |s: &mut State| {
                if kind_revert == "app" {
                    s.mutate(Command::RevertApp(target_revert.clone()));
                } else {
                    s.mutate(Command::RevertSite(target_revert.clone()));
                }
                s.refresh();
            }),
        );
    }
    if ignored {
        let kind = kind.to_string();
        let target = target_owned.clone();
        actions1 = actions1.child(
            common::text_button(
                format!("list-restore-{kind}-{target}"),
                &t(lang, "settings.lists.restore"),
                p,
                false,
            )
            .on_press(move |s: &mut State| {
                s.mutate(Command::Restore(kind.clone(), target.clone()));
                s.refresh();
            }),
        );
    } else {
        let kind_ignore = kind.to_string();
        let target_ignore = target_owned.clone();
        actions1 = actions1
            .child(
                common::text_button(
                    format!("list-ignore-{kind}-{target}"),
                    &t(lang, "settings.lists.ignored"),
                    p,
                    false,
                )
                .on_press(move |s: &mut State| {
                    s.mutate(Command::Ignore(kind_ignore.clone(), target_ignore.clone()));
                    s.refresh();
                }),
            )
            .child(
                common::text_button(
                    format!("list-archive-{kind}-{target}"),
                    &t(lang, "settings.lists.archive"),
                    p,
                    false,
                )
                .on_press({
                    let kind = kind.to_string();
                    let target = target_owned.clone();
                    move |s: &mut State| {
                        s.mutate(Command::Archive(kind.clone(), target.clone()));
                        s.refresh();
                    }
                }),
            );
    }

    let mut actions2 = row()
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(6.0)
        .child(
            map_field(
                s,
                MapKind::Row,
                &limit_key,
                &t(lang, "settings.lists.limitPlaceholder"),
                p,
                Some(100.0),
            ),
        )
        .child(
            common::text_button(
                format!("list-limit-save-{kind}-{target}"),
                &t(lang, "settings.lists.setLimit"),
                p,
                false,
            )
            .on_press({
                let kind = kind.to_string();
                let target = target_owned.clone();
                move |s: &mut State| set_limit_row(s, &kind, &target)
            }),
        );
    if let Some(max) = limit {
        actions2 = actions2
            .child(
                text(tf_count(
                    lang,
                    "settings.limits.used",
                    max,
                    &[("used", &num(lang, used)), ("max", &num(lang, max))],
                ))
                .font(common::style(12.5, if used > max { 700.0 } else { 500.0 }))
                .color(if used > max { p.danger } else { p.ink_muted }),
            )
            .child(
                common::text_button(
                    format!("list-limit-clear-{kind}-{target}"),
                    &t(lang, "settings.lists.clearLimit"),
                    p,
                    false,
                )
                .on_press({
                    let target = target_owned.clone();
                    move |s: &mut State| {
                        s.mutate(Command::RemoveLimit(target.clone()));
                        s.refresh();
                    }
                }),
            );
    }
    if !ignored {
        actions2 = actions2
            .child(map_field(
                s,
                MapKind::Row,
                &cat_key,
                &t(lang, "settings.lists.categoryPlaceholder"),
                p,
                Some(130.0),
            ))
            .child(
                common::text_button(
                    format!("list-cat-add-{kind}-{target}"),
                    &t(lang, "settings.lists.addToCategory"),
                    p,
                    false,
                )
                .on_press({
                    let kind = kind.to_string();
                    let target = target_owned.clone();
                    move |s: &mut State| categorize_row(s, &kind, &target)
                }),
            );
    }

    let mut row_card = col()
        .key(format!("list-row-{kind}-{target}"))
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(12.0)
        .fill(p.surface_soft.alpha(if ignored { 0.25 } else { 0.4 }))
        .child(top)
        .child(actions1)
        .child(actions2);
    let tag = format!("{kind}-{target}");
    if let Some(editor) = schedule_editor(s, p, lang, kind, target, &tag) {
        row_card = row_card.child(editor);
    }
    row_card
}

fn lists_section(s: &State, p: Palette, lang: Lang) -> El {
    let is_apps = s.lists_tab == ListsTab::Apps;
    let tabs = row()
        .key("lists-tabs")
        .gap(2.0)
        .padding(4.0)
        .radius(999.0)
        .fill(p.surface_soft)
        .child(
            common::pill(
                "lists-tab-apps",
                &t(lang, "settings.lists.tab.apps"),
                is_apps,
                p,
            )
            .on_press(|s: &mut State| {
                s.lists_tab = ListsTab::Apps;
                s.archived_open = false;
            }),
        )
        .child(
            common::pill(
                "lists-tab-sites",
                &t(lang, "settings.lists.tab.sites"),
                !is_apps,
                p,
            )
            .on_press(|s: &mut State| {
                s.lists_tab = ListsTab::Sites;
                s.archived_open = false;
            }),
        );

    let search = common::field(&s.settings_search, p, 36.0)
        .key("settings-search")
        .label(t(lang, "settings.lists.search"))
        .placeholder(t(lang, "settings.lists.search"), p.ink_muted)
        .on_edit(|s: &mut State| &mut s.settings_search)
        .on_input_change(|_s: &mut State, tx: &mut Tx| tx.instant());

    let needle = s.settings_search.text.trim().to_lowercase();
    let source: Vec<(String, String)> = if is_apps {
        s.snapshot.known_apps.clone()
    } else {
        s.snapshot.known_sites.clone()
    };
    let total = source.len();
    let filtered: Vec<(String, String)> = source
        .into_iter()
        .filter(|(id, display)| {
            needle.is_empty()
                || id.to_lowercase().contains(&needle)
                || display.to_lowercase().contains(&needle)
        })
        .collect();

    let kind = if is_apps { "app" } else { "site" };
    let mut children = vec![tabs, search];
    if filtered.is_empty() {
        let key = if total == 0 {
            if is_apps {
                "settings.lists.empty.apps"
            } else {
                "settings.lists.empty.sites"
            }
        } else {
            "settings.lists.noResults"
        };
        children.push(
            text(t(lang, key))
                .key("lists-empty")
                .font(common::style(13.5, 500.0))
                .color(p.ink_muted)
                .padding(8.0),
        );
    } else {
        for (id, display) in &filtered {
            children.push(list_row(s, p, lang, kind, id, display));
        }
    }

    // Archived section for the current tab's kind.
    let archived: Vec<(String, String)> = s
        .snapshot
        .archived
        .iter()
        .filter(|(k, _)| k == kind)
        .cloned()
        .collect();
    let archived_head = row()
        .key("archived-toggle")
        .role("button")
        .label(t(lang, "settings.lists.archivedSection"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .padding(4.0)
        .radius(6.0)
        .hover_fill(p.surface_soft)
        .on_press(|s: &mut State| s.archived_open = !s.archived_open)
        .child(
            text(format!(
                "{} {} ({})",
                if s.archived_open { "▾" } else { "▸" },
                t(lang, "settings.lists.archivedSection"),
                archived.len()
            ))
            .font(common::style(13.0, 700.0))
            .color(p.ink_muted),
        );
    children.push(el().key("lists-divider").w_full().h(1.0).fill(p.border));
    children.push(archived_head);
    if s.archived_open {
        if archived.is_empty() {
            children.push(
                text(t(lang, "settings.lists.emptyArchived"))
                    .key("lists-empty-archived")
                    .font(common::style(13.0, 500.0))
                    .color(p.ink_muted)
                    .padding(4.0),
            );
        } else {
            for (k, target) in archived {
                let target_del = target.clone();
                let kind_del = k.clone();
                children.push(
                    row()
                        .key(format!("archived-{k}-{target}"))
                        .w_full()
                        .center_y()
                        .gap(8.0)
                        .padding(6.0)
                        .radius(8.0)
                        .fill(p.surface_soft.alpha(0.35))
                        .child(
                            text(target.clone())
                                .font(common::style(13.0, 600.0))
                                .color(p.ink)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(
                            common::text_button(
                                format!("archived-restore-{k}-{target}"),
                                &t(lang, "settings.lists.unarchive"),
                                p,
                                false,
                            )
                            .on_press(move |s: &mut State| {
                                s.mutate(Command::Unarchive(
                                    kind_del.clone(),
                                    target_del.clone(),
                                ));
                                s.refresh();
                            }),
                        ),
                );
            }
        }
    }

    section("settings-lists", p, t(lang, "settings.section.lists"), children)
}


fn data_field(key: &str, label: String, field: El, p: Palette, grow: bool, width: Option<f32>) -> El {
    let mut group = col()
        .key(format!("{key}-group"))
        .gap(4.0)
        .min_w(0.0)
        .child(
            text(label)
                .key(format!("{key}-label"))
                .font(common::style(12.0, 700.0))
                .color(p.ink_muted),
        )
        .child(field.w_full());
    if grow {
        group = group.grow(1.0).min_w(200.0);
    }
    if let Some(w) = width {
        group = group.w(w).shrink();
    }
    group
}

fn dialog_options(title: String, current: &str, default_name: &str, filter: &str, ext: &str) -> FileDialogOptions {
    let current = current.trim();
    let path = std::path::Path::new(current);
    let (directory, file_name) = if current.is_empty() {
        (None, default_name.to_string())
    } else if path.is_dir() {
        (Some(path.to_path_buf()), default_name.to_string())
    } else {
        (
            path.parent().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf()),
            path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| default_name.to_string()),
        )
    };
    FileDialogOptions {
        title,
        directory,
        file_name: Some(file_name),
        ..FileDialogOptions::default()
    }
    .filter(filter, &[ext])
}

fn data_section(s: &State, p: Palette, lang: Lang) -> El {
    let mut children = vec![];
    let backup_field = common::field(&s.backup_path, p, 34.0)
        .key("data-backup-path")
        .dir(Direction::Ltr)
        .label(t(lang, "settings.data.backupPlaceholder"))
        .placeholder(t(lang, "settings.data.backupPlaceholder"), p.ink_muted)
        .on_edit(|s: &mut State| &mut s.backup_path);
    let backup_row = row()
        .key("data-backup-row")
        .w_full()
        .flex_wrap()
        .items_end()
        .gap(8.0)
        .child(data_field(
            "data-backup-path",
            t(lang, "settings.data.backupPathLabel"),
            backup_field,
            p,
            true,
            None,
        ))
        .child(
            common::text_button("data-backup-browse", &t(lang, "settings.data.browse"), p, false)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let options = dialog_options(
                        t(lang, "settings.data.backupPathLabel"),
                        &s.backup_path.text,
                        "rasid-backup.db",
                        "Database",
                        "db",
                    );
                    tx.save_file(options, |s: &mut State, result, tx| {
                        if let Ok(Some(path)) = result {
                            s.backup_path.replace_text(path.to_string_lossy().into_owned());
                            tx.instant();
                        }
                    });
                }),
        )
        .child(
            common::primary_button("data-backup", &t(lang, "settings.data.backup"), p)
                .on_press(|s: &mut State| s.backup_database()),
        );
    children.push(backup_row);

    let export_field = common::field(&s.export_path, p, 34.0)
        .key("data-export-path")
        .dir(Direction::Ltr)
        .label(t(lang, "settings.data.exportPlaceholder"))
        .placeholder(t(lang, "settings.data.exportPlaceholder"), p.ink_muted)
        .on_edit(|s: &mut State| &mut s.export_path);
    let from_field = common::field(&s.export_from, p, 34.0)
        .key("data-export-from")
        .dir(Direction::Ltr)
        .label(t(lang, "settings.data.fromPlaceholder"))
        .placeholder(t(lang, "settings.data.fromPlaceholder"), p.ink_muted)
        .on_edit(|s: &mut State| &mut s.export_from);
    let to_field = common::field(&s.export_to, p, 34.0)
        .key("data-export-to")
        .dir(Direction::Ltr)
        .label(t(lang, "settings.data.toPlaceholder"))
        .placeholder(t(lang, "settings.data.toPlaceholder"), p.ink_muted)
        .on_edit(|s: &mut State| &mut s.export_to);
    let export_row = row()
        .key("data-export-row")
        .w_full()
        .flex_wrap()
        .items_end()
        .gap(8.0)
        .child(data_field(
            "data-export-path",
            t(lang, "settings.data.exportPathLabel"),
            export_field,
            p,
            true,
            None,
        ))
        .child(data_field(
            "data-export-from",
            t(lang, "settings.data.fromLabel"),
            from_field,
            p,
            false,
            Some(144.0),
        ))
        .child(data_field(
            "data-export-to",
            t(lang, "settings.data.toLabel"),
            to_field,
            p,
            false,
            Some(144.0),
        ))
        .child(
            common::text_button("data-export-browse", &t(lang, "settings.data.browse"), p, false)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let options = dialog_options(
                        t(lang, "settings.data.exportPathLabel"),
                        &s.export_path.text,
                        "rasid-export.csv",
                        "CSV",
                        "csv",
                    );
                    tx.save_file(options, |s: &mut State, result, tx| {
                        if let Ok(Some(path)) = result {
                            s.export_path.replace_text(path.to_string_lossy().into_owned());
                            tx.instant();
                        }
                    });
                }),
        )
        .child(
            common::text_button("data-export", &t(lang, "settings.data.export"), p, false)
                .on_press(|s: &mut State| s.export_csv()),
        );
    children.push(export_row);
    children.push(
        text(t(lang, "settings.data.exportHint"))
            .key("data-export-hint")
            .font(common::style(12.0, 500.0))
            .color(p.ink_muted)
            .wrap(),
    );

    let json_field = common::field(&s.json_path, p, 34.0)
        .key("data-json-path")
        .dir(Direction::Ltr)
        .label(t(lang, "settings.data.jsonPlaceholder"))
        .placeholder(t(lang, "settings.data.jsonPlaceholder"), p.ink_muted)
        .on_edit(|s: &mut State| &mut s.json_path);
    let json_row = row()
        .key("data-json-row")
        .w_full()
        .flex_wrap()
        .items_end()
        .gap(8.0)
        .child(data_field(
            "data-json-path",
            t(lang, "settings.data.jsonPathLabel"),
            json_field,
            p,
            true,
            None,
        ))
        .child(
            common::text_button("data-json-browse", &t(lang, "settings.data.browse"), p, false)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let options = dialog_options(
                        t(lang, "settings.data.jsonPathLabel"),
                        &s.json_path.text,
                        "rasid-backup.json",
                        "JSON",
                        "json",
                    );
                    tx.open_file(options, |s: &mut State, result, tx| {
                        if let Ok(Some(path)) = result {
                            s.json_path.replace_text(path.to_string_lossy().into_owned());
                            tx.instant();
                        }
                    });
                }),
        )
        .child(
            common::text_button("data-json-export", &t(lang, "settings.data.exportJson"), p, false)
                .on_press(|s: &mut State| s.export_json()),
        )
        .child(
            common::text_button("data-json-import", &t(lang, "settings.data.importJson"), p, false)
                .on_press(|s: &mut State| s.import_json()),
        );
    children.push(json_row);
    children.push(
        text(t(lang, "settings.data.jsonHint"))
            .key("data-json-hint")
            .font(common::style(12.0, 500.0))
            .color(p.ink_muted)
            .wrap(),
    );

    let restore_field = common::field(&s.restore_path, p, 34.0)
        .key("data-restore-path")
        .dir(Direction::Ltr)
        .label(t(lang, "settings.data.restorePlaceholder"))
        .placeholder(t(lang, "settings.data.restorePlaceholder"), p.ink_muted)
        .on_edit(|s: &mut State| &mut s.restore_path);
    let mut restore_row = row()
        .key("data-restore-row")
        .w_full()
        .flex_wrap()
        .items_end()
        .gap(8.0)
        .child(data_field(
            "data-restore-path",
            t(lang, "settings.data.restorePathLabel"),
            restore_field,
            p,
            true,
            None,
        ));
    if s.restore_confirming {
        restore_row = restore_row
            .child(
                common::text_button(
                    "data-restore-confirm",
                    &t(lang, "settings.data.confirm"),
                    p,
                    true,
                )
                .on_press(|s: &mut State| s.confirm_restore()),
            )
            .child(
                common::text_button("data-restore-cancel", &t(lang, "settings.data.cancel"), p, false)
                    .on_press(|s: &mut State| s.cancel_restore()),
            );
    } else {
        restore_row = restore_row
            .child(
                common::text_button("data-restore-browse", &t(lang, "settings.data.browse"), p, false)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        let options = dialog_options(
                            t(lang, "settings.data.restorePathLabel"),
                            &s.restore_path.text,
                            "rasid-backup.db",
                            "Database",
                            "db",
                        );
                        tx.open_file(options, |s: &mut State, result, tx| {
                            if let Ok(Some(path)) = result {
                                s.restore_path.replace_text(path.to_string_lossy().into_owned());
                                tx.instant();
                            }
                        });
                    }),
            )
            .child(
                common::text_button("data-restore", &t(lang, "settings.data.restore"), p, true)
                    .on_press(|s: &mut State| s.prepare_restore()),
            );
    }
    children.push(restore_row);
    if s.restore_confirming {
        children.push(
            text(t(lang, "settings.data.restoreConfirm"))
                .key("data-restore-warning")
                .font(common::style(12.5, 700.0))
                .color(p.danger)
                .wrap(),
        );
    }

    let mut retention_row = row()
        .key("data-retention-row")
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(8.0)
        .child(
            text(t(lang, "settings.data.retention"))
                .font(common::style(13.0, 700.0))
                .color(p.ink_muted),
        );
    for months in [3i64, 6, 12, 0] {
        let label = if months == 0 {
            t(lang, "settings.data.retention.forever")
        } else {
            t_count(lang, "settings.data.retention.months", months)
        };
        retention_row = retention_row.child(
            common::pill(
                format!("retention-{months}"),
                &label,
                s.snapshot.retention_months == months,
                p,
            )
            .on_press(move |s: &mut State| s.set_retention(months)),
        );
    }
    retention_row = retention_row.child(destructive_button(
        "retention-prune".to_string(),
        &t(lang, "settings.data.prune"),
        p,
        lang,
        s.pending_confirm.as_deref() == Some("retention-prune"),
        |s: &mut State| s.prune_logs(),
    ));
    children.push(retention_row);

    if let Some(detail) = &s.snapshot.maintenance_error {
        children.push(
            text(tf(lang, "settings.data.error", &[("detail", detail)]))
                .key("data-maintenance-error")
                .font(common::style(12.5, 700.0))
                .color(p.danger)
                .wrap(),
        );
    }
    section("settings-data", p, t(lang, "settings.section.data"), children)
}

pub fn page(s: &State, p: Palette, lang: Lang, dark: bool) -> El {
    let general_panel = {
        let lang_options = [
            ("auto", t(lang, "settings.language.auto")),
            ("ar", "العربية".to_string()),
            ("en", "English".to_string()),
        ];
        let theme_options = [
            ("system", t(lang, "settings.theme.system")),
            ("light", t(lang, "settings.theme.light")),
            ("dark", t(lang, "settings.theme.dark")),
            ("contrast", t(lang, "settings.theme.contrast")),
        ];
        let language_col = col()
            .key("settings-lang-col")
            .gap(6.0)
            .child(
                text(t(lang, "settings.language.label"))
                    .font(common::style(13.0, 700.0))
                    .color(p.ink_muted),
            )
            .child(segmented("lang", &lang_options, &s.lang_setting, p));
        let theme_col = col()
            .key("settings-theme-col")
            .gap(6.0)
            .child(
                text(t(lang, "settings.section.theme"))
                    .font(common::style(13.0, 700.0))
                    .color(p.ink_muted),
            )
            .child(segmented("theme", &theme_options, &s.theme_setting, p));
        let summary_options = [
            ("off", t(lang, "settings.summary.off")),
            ("daily", t(lang, "settings.summary.daily")),
            ("weekly", t(lang, "settings.summary.weekly")),
        ];
        let summary_col = col()
            .key("settings-summary-col")
            .gap(6.0)
            .child(
                text(t(lang, "settings.summary.label"))
                    .font(common::style(13.0, 700.0))
                    .color(p.ink_muted),
            )
            .child(segmented("summary", &summary_options, &s.snapshot.summary_frequency, p));
        let startup_col = s.snapshot.login_item_supported.then(|| {
            let on = s.snapshot.login_item_enabled;
            let toggle = el()
                .key("settings-startup")
                .role("switch")
                .label(t(lang, "settings.startup.label"))
                .checked(on)
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .size(46.0, 26.0)
                .radius(13.0)
                .fill(if on { p.accent } else { p.surface_soft })
                .border(1.0, if on { p.accent } else { p.border })
                .on_press(|s: &mut State| s.set_login_item(!s.snapshot.login_item_enabled))
                .child(
                    el().key("settings-startup-knob")
                        .size(20.0, 20.0)
                        .radius(10.0)
                        .absolute(if on { 23.0 } else { 3.0 }, 3.0)
                        .fill(if on { p.accent_ink } else { p.ink_muted })
                        .shadow(1.0, 2.0, p.shadow),
                );
            col()
                .key("settings-startup-col")
                .gap(6.0)
                .child(
                    text(t(lang, "settings.startup.label"))
                        .font(common::style(13.0, 700.0))
                        .color(p.ink_muted),
                )
                .child(
                    row()
                        .items_center()
                        .gap(10.0)
                        .child(toggle)
                        .child(
                            text(t(lang, "settings.startup.hint"))
                                .font(common::style(12.5, 500.0))
                                .color(p.ink_muted)
                                .max_w(230.0)
                                .wrap(),
                        ),
                )
        });
        let mut focus_group = row()
            .key("focus-duration-group")
            .gap(2.0)
            .padding(4.0)
            .radius(999.0)
            .fill(p.surface_soft)
            .center_y();
        for minutes in [25i64, 45, 60] {
            let label = t_count(lang, "focus.minutes", minutes);
            focus_group = focus_group.child(
                common::pill(
                    format!("focus-minutes-{minutes}"),
                    &label,
                    s.snapshot.focus_minutes == minutes,
                    p,
                )
                .on_press(move |s: &mut State| s.set_focus_minutes(minutes)),
            );
        }
        let focus_col = col()
            .key("settings-focus-col")
            .gap(6.0)
            .child(
                text(t(lang, "focus.duration"))
                    .font(common::style(13.0, 700.0))
                    .color(p.ink_muted),
            )
            .child(focus_group);
        let mut idle_group = row()
            .key("idle-duration-group")
            .gap(2.0)
            .padding(4.0)
            .radius(999.0)
            .fill(p.surface_soft)
            .center_y();
        for seconds in [300i64, 600, 900] {
            let label = t_count(lang, "settings.idle.minutes", seconds / 60);
            idle_group = idle_group.child(
                common::pill(
                    format!("idle-{seconds}"),
                    &label,
                    s.snapshot.idle_threshold_seconds == seconds,
                    p,
                )
                .on_press(move |s: &mut State| s.set_idle_threshold(seconds)),
            );
        }
        let idle_col = col()
            .key("settings-idle-col")
            .gap(6.0)
            .child(
                text(t(lang, "settings.idle.label"))
                    .font(common::style(13.0, 700.0))
                    .color(p.ink_muted),
            )
            .child(idle_group);
        let mut general_row = row()
            .key("settings-general-row")
            .w_full()
            .flex_wrap()
            .gap(36.0)
            .items_start()
            .child(language_col)
            .child(theme_col)
            .child(summary_col)
            .child(focus_col)
            .child(idle_col);
        if let Some(startup_col) = startup_col {
            general_row = general_row.child(startup_col);
        }
        let mut shortcut_row = row()
            .key("settings-shortcuts")
            .w_full()
            .flex_wrap()
            .gap(14.0)
            .items_center()
            .child(
                text(t(lang, "settings.shortcuts.title"))
                    .font(common::style(13.0, 700.0))
                    .color(p.ink_muted),
            );
        for (key, keys, label_key) in [
            ("shortcut-overview", "Ctrl+1", "shortcuts.overview"),
            ("shortcut-insights", "Ctrl+2", "shortcuts.insights"),
            ("shortcut-analysis", "Ctrl+3", "shortcuts.analysis"),
            ("shortcut-timeline", "Ctrl+4", "shortcuts.timeline"),
            ("shortcut-settings", "Ctrl+,", "shortcuts.settings"),
            ("shortcut-focus", "F", "shortcuts.focus"),
            ("shortcut-close", "Esc", "shortcuts.close"),
        ] {
            shortcut_row = shortcut_row.child(
                row()
                    .key(key)
                    .gap(6.0)
                    .center_y()
                    .child(common::keycap(keys, p))
                    .child(
                        text(t(lang, label_key))
                            .font(common::style(12.0, 600.0))
                            .color(p.ink_muted),
                    ),
            );
        }
        let reset_row = row()
            .key("settings-limit-reset-row")
            .w_full()
            .center_y()
            .gap(10.0)
            .child(
                text(t(lang, "settings.limits.resetLabel"))
                    .font(common::style(13.0, 700.0))
                    .color(p.ink_muted),
            )
            .child(
                common::text_button(
                    "reset-limit-snoozes",
                    &t(lang, "settings.limits.resetSnoozes"),
                    p,
                    false,
                )
                .on_press(|s: &mut State| s.reset_limit_snoozes()),
            );
        section(
            "settings-general",
            p,
            t(lang, "settings.section.general"),
            vec![general_row, reset_row, shortcut_row],
        )
    };

    let mut tabs = row()
        .key("settings-tabs")
        .w_full()
        .max_w(1060.0)
        .self_center()
        .flex_wrap()
        .gap(6.0)
        .center_y();
    for (tab, id) in [
        (SettingsTab::General, "general"),
        (SettingsTab::Data, "data"),
        (SettingsTab::Goals, "goals"),
        (SettingsTab::Categories, "categories"),
        (SettingsTab::Lists, "lists"),
    ] {
        tabs = tabs.child(
            common::pill(
                format!("settings-tab-{id}"),
                &t(lang, &format!("settings.section.{id}")),
                s.settings_tab == tab,
                p,
            )
            .on_press(move |s: &mut State| {
                s.settings_tab = tab;
                s.pending_confirm = None;
            }),
        );
    }

    let active = match s.settings_tab {
        SettingsTab::General => general_panel,
        SettingsTab::Data => data_section(s, p, lang),
        SettingsTab::Goals => goals_section(s, p, lang),
        SettingsTab::Categories => categories_section(s, p, lang, dark),
        SettingsTab::Lists => lists_section(s, p, lang),
    };
    let body = col()
        .key("settings-body")
        .w_full()
        .max_w(1060.0)
        .self_center()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .gap(16.0)
        .padding(4.0)
        .child(active);

    col()
        .key("settings-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(tabs)
        .child(body)
}
