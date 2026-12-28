# راصد

[English](README.md) · العربية

[![الترخيص](https://img.shields.io/github/license/Saqr-Sayed/rasid)](LICENSE)

**راصد** متتبّع هادئ لوقتك على سطح مكتب Linux. يحتفظ بسجل خاص لما يحدث فعلاً في يومك — التطبيقات والنوافذ المفتوحة، والوسائط التي تشغّلها، والملفات التي تلمسها، وأوقات الإقلاع والنوم والاستيقاظ — ثم يعرضها في خط زمني ونظرة عامة واضحة.

كل شيء يبقى في ملف SQLite واحد على جهازك. بلا حسابات، بلا سحابة، بلا تتبّع خارجي.

## ماذا يسجّل؟

- **التطبيقات والنوافذ** — كل نافذة في المقدمة مع وقت البدء والانتهاء، وأسماء ودّية للتطبيقات يمكنك تعديلها.
- **الوسائط** — المقطع أو الفيلم أو الحلقة التي تعمل فعلاً في المشغّلات التي تدعم MPRIS مثل Spotify وVLC وmpv.
- **الملفات** — الإنشاء والحذف وإعادة التسمية في مجلدات سطح المكتب والمستندات والتنزيلات والصور والفيديو والموسيقى، مجمّعة في ملخّصات قصيرة.
- **الجلسات** — الإقلاع وتسجيل الدخول والخروج والقفل والنوم والاستيقاظ وإيقاف التشغيل.

## ماذا تحصل عليه؟

- نظرة عامة يومية وأسبوعية وشهرية مع متوسطات ومخطط لإيقاع الأسابيع.
- **رؤى أسبوعية**: إجمالي الوقت مقارنة بالأسبوع الماضي، أكثر تطبيق وموقع وفئة، ساعة الذروة، أطول جلسة، تنقّلات التطبيقات، واستخدام الليل.
- **جلسات تركيز** من الشريط العلوي بمدة 25 أو 45 أو 60 دقيقة مع إشعار عند الانتهاء.
- خط زمني للنشاط مع تصفية حسب الفترة وبحث.
- تقارير حسب الفئة والتطبيق والموقع والمسلسل أو الحلقة، وشجرة مسلسلات للأفلام والحلقات.
- حدود يومية لكل تطبيق أو موقع أو فئة، مع إشعارات لا تتكرر قبل مرور عشر دقائق.
- فئات وأسماء مخصصة وقوائم أرشفة وتجاهل، كلها قابلة للتعديل من الإعدادات.
- واجهة عربية وإنجليزية، ومظهر فاتح أو داكن أو تلقائي، وخيار التشغيل عند تسجيل الدخول.

إغلاق النافذة يغلق الواجهة فقط؛ تبقى خدمة الخلفية تجمع النشاط.

## كيف يعمل المشروع؟

| الجزء | وظيفته |
|---|---|
| `rasid-core` | منطق التتبّع المشترك والتصنيف وقاعدة بيانات SQLite. |
| `rasid-daemon` | خدمة خلفية على D-Bus تراقب النافذة النشطة ووسائط MPRIS والملفات وجلسات logind. |
| `rasid-rune` | تطبيق سطح المكتب الأصلي المبني بـ [Rune](https://github.com/anomalyco/rune). يتصل بالخدمة عبر D-Bus ويعود إلى القراءة المباشرة من قاعدة البيانات عند غيابها. |
| `packaging/` | ملف سطح المكتب والأيقونات ووحدة systemd وإضافة GNOME Shell باسم `rasid@saqr`. |

## البناء والتثبيت (Linux / GNOME)

تحتاج إلى Rust 1.99.1 (المثبّت في `rust-toolchain.toml`)، والحزمتين `libxkbcommon0` و`libwayland-client0`، ومشغّل Vulkan أو مسار المعالج الاحتياطي في Rune.

```sh
cargo build --release -p rasid-rune -p rasid-daemon
```

ثم ثبّت المكوّنات في مجلد المستخدم:

```sh
mkdir -p ~/.local/bin ~/.config/systemd/user ~/.local/share/applications \
  ~/.local/share/icons/hicolor ~/.local/share/gnome-shell/extensions

cp target/release/rasid-rune target/release/rasid-daemon ~/.local/bin/
cp packaging/rasid.service ~/.config/systemd/user/
cp packaging/com.saqr.rasid.desktop ~/.local/share/applications/
cp -r packaging/icons/hicolor/* ~/.local/share/icons/hicolor/
cp -r packaging/rasid@saqr ~/.local/share/gnome-shell/extensions/

systemctl --user daemon-reload
systemctl --user enable --now rasid.service
gnome-extensions enable rasid@saqr
```

إذا لم تلتقط GNOME الإضافة فوراً، فاخرج من الجلسة ثم ادخل مرة أخرى. بعد ذلك شغّل **راصد** من قائمة التطبيقات أو نفّذ `rasid-rune`.

للتأكد من أن الخدمة تعمل:

```sh
systemctl --user status rasid.service
sqlite3 ~/.local/share/rasid/activity.db \
  "SELECT detail, datetime(start_time, 'unixepoch')
   FROM activity_logs WHERE event_type = 'system'
   ORDER BY id DESC LIMIT 10;"
```

## أين توجد بياناتك؟

- قاعدة البيانات: `~/.local/share/rasid/activity.db`
- سجلات الخدمة: `journalctl --user -u rasid.service`

للنسخ الاحتياطي انسخ ملف قاعدة البيانات، وللبدء من جديد أوقف الخدمة واحذف الملف.

## الخصوصية

راصد لا يتصل بأي خادم ولا يحتوي على أدوات تحليل. اتصال D-Bus وقاعدة بيانات SQLite محليان بالكامل على جهازك.

## المساهمة

الأخطاء والإصلاحات الصغيرة مرحّب بها. للتغييرات الأكبر افتح مشكلة أولاً حتى نتفق على الاتجاه. راجع [CONTRIBUTING.md](CONTRIBUTING.md) لخطوات التطوير والاختبار.

## الترخيص

[MIT](LICENSE) © 2026 سيد صقر.
