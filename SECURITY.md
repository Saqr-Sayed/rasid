# Security

Rasid stores your activity locally and never sends your activity data
anywhere; most "security issues" here are actually privacy expectations, and
we take both seriously.

## Reporting a vulnerability

Please **do not** open a public issue for security problems. Instead, email
the maintainer directly (visible on the GitHub profile) or use the private
vulnerability reporting form on the repository's **Security** tab — either
way, we respond promptly and will credit you in the release notes.

## Being careful with your data

- The SQLite database is stored unencrypted on disk (`~/.local/share/rasid/activity.db`).
  On a shared or untrusted machine, encrypt your disk or move the DB location
  to an encrypted volume.
- The D-Bus and local SQLite channels are local only. Rasid makes no background
  outbound network calls; only pressing **Check now** in Settings → General
  contacts GitHub's release API to look for an update, and it sends no local
  data.

## Scope

Only the code in this repository is in scope. The GNOME extension ships with
no network capability. Verify downloaded binaries or packages against the
release notes if you install builds from elsewhere.
