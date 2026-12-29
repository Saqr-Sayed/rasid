#!/usr/bin/env python3
"""AT-SPI smoke check for a running Rasid window (GNOME 51 + Orca).

Prerequisites:
  gsettings set org.gnome.desktop.interface toolkit-accessibility true
  gsettings set org.gnome.desktop.a11y.applications screen-reader-enabled true
  launch `rasid-rune` in the same graphical session

The script checks Arabic accessible names, keyboard shortcut attributes
(`keyshortcuts` / Action key bindings), and that every interactive control in
each view has a non-empty accessible name.
"""
import os
import sys
import time

import pyatspi


def all_nodes(node, out=None):
    if out is None:
        out = []
    try:
        out.append(node)
    except Exception:
        return out
    for i in range(node.childCount):
        try:
            all_nodes(node.getChildAtIndex(i), out)
        except Exception:
            pass
    return out


def attrs(node):
    try:
        return dict(a.split(":", 1) for a in node.getAttributes() if ":" in a)
    except Exception:
        return {}


def find_app(name="rasid-rune"):
    desktop = pyatspi.Registry.getDesktop(0)
    for i in range(desktop.childCount):
        app = desktop.getChildAtIndex(i)
        if app and app.name == name:
            return app
    return None


def find_button(win, name):
    for node in all_nodes(win):
        try:
            if node.getRoleName() == "button" and node.name == name:
                return node
        except Exception:
            pass
    return None


def main():
    app = find_app()
    if app is None:
        print("rasid-rune is not on the AT-SPI bus; enable accessibility and relaunch it.")
        return 1
    win = app.getChildAtIndex(0)
    assert win.getRoleName() == "frame", win.getRoleName()
    print(f"frame: {win.name!r}")

    for _ in range(20):
        nodes = all_nodes(win)
        if not any(n.getRoleName() == "label" and n.name == "…" for n in nodes):
            break
        time.sleep(0.5)

    nav = {
        "نظرة عامة": "Ctrl+1",
        "رؤى": "Ctrl+2",
        "التحليل": "Ctrl+3",
        "سجل النشاط": "Ctrl+4",
        "الإعدادات": "Ctrl+,",
    }
    for name, expected in nav.items():
        button = find_button(win, name)
        assert button is not None, f"missing nav button: {name}"
        got = attrs(button).get("keyshortcuts", "")
        assert got == expected, f"{name}: expected {expected}, got {got}"
    print("nav shortcuts: OK")
    current = find_app()
    find_button(current.getChildAtIndex(0), "نظرة عامة").queryAction().doAction(0)
    time.sleep(0.8)

    focus = find_button(win, "بدء التركيز")
    if focus is None:
        focus = find_button(win, "إيقاف التركيز")
    assert focus is not None, "focus control missing"
    assert attrs(focus).get("keyshortcuts") == "F", attrs(focus)
    assert focus.queryAction().getKeyBinding(0) == "F"
    print("focus shortcut: OK")

    interactive_roles = {
        "button", "link", "check box", "radio button", "toggle button",
        "entry", "spin button", "combo box", "menu item", "tab", "slider",
    }
    for nav_name in nav:
        label = nav_name
        current = find_app()
        assert current is not None, "app disappeared"
        win = current.getChildAtIndex(0)
        button = find_button(win, nav_name)
        for _ in range(10):
            if button is not None:
                break
            time.sleep(0.3)
            current = find_app()
            win = current.getChildAtIndex(0)
            button = find_button(win, nav_name)
        assert button is not None, f"missing nav button: {nav_name}"
        button.queryAction().doAction(0)
        time.sleep(1.0)
        if nav_name == "رؤى":
            for _ in range(10):
                current = find_app()
                win = current.getChildAtIndex(0)
                if not any(n.getRoleName() == "label" and n.name == "…" for n in all_nodes(win)):
                    break
                time.sleep(0.5)
        current = find_app()
        win = current.getChildAtIndex(0)
        nodes = all_nodes(win)
        interactive = [n for n in nodes if n.getRoleName() in interactive_roles]
        unnamed = [
            n.getRoleName()
            for n in interactive
            if not (getattr(n, "name", "") or "").strip()
        ]
        assert not unnamed, f"unnamed controls in {label}: {unnamed}"
        print(f"view {label}: {len(nodes)} nodes, {len(interactive)} interactive, all named")

    # Settings is split into tabs; each tab must expose only named controls.
    current = find_app()
    win = current.getChildAtIndex(0)
    for tab_name in [
        "عام",
        "البيانات والنسخ الاحتياطي",
        "الأهداف الأسبوعية",
        "إدارة الفئات",
        "التطبيقات والمواقع",
    ]:
        tab = find_button(win, tab_name)
        assert tab is not None, f"missing settings tab: {tab_name}"
        tab.queryAction().doAction(0)
        time.sleep(0.5)
        current = find_app()
        win = current.getChildAtIndex(0)
        nodes = all_nodes(win)
        interactive = [n for n in nodes if n.getRoleName() in interactive_roles]
        unnamed = [
            n.getRoleName()
            for n in interactive
            if not (getattr(n, "name", "") or "").strip()
        ]
        assert not unnamed, f"unnamed controls in settings tab {tab_name}: {unnamed}"
        print(f"settings tab {tab_name}: {len(nodes)} nodes, {len(interactive)} interactive, all named")

    find_button(win, "نظرة عامة").queryAction().doAction(0)
    print("AT_SPI_SMOKE_OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
