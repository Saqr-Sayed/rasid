# راصد

[English](README.md) · العربية

[![الترخيص](https://img.shields.io/github/license/Saqr-Sayed/rasid)](LICENSE)

**راصد** متتبّع هادئ لوقتك على سطح مكتب Linux وWindows 10/11 وmacOS 13+. يحتفظ بسجل خاص لما يحدث فعلاً في يومك — التطبيقات والنوافذ المفتوحة، والوسائط التي تشغّلها، والملفات التي تعمل عليها، وأوقات إقلاع النظام وسكونه واستيقاظه — ثم يعرضها في خط زمني ونظرة عامة واضحة.

كل شيء يبقى في ملف SQLite واحد على جهازك. بلا حسابات، بلا سحابة، بلا تتبّع خارجي.

## ماذا يسجّل؟

- **التطبيقات والنوافذ** — كل نافذة في المقدمة مع وقت البدء والانتهاء، وأسماء ودّية للتطبيقات يمكنك تعديلها.
- **الوسائط** — المقطع أو الفيلم أو الحلقة قيد التشغيل فعلياً في المشغّلات التي تدعم MPRIS على Linux، أو SMTC على Windows، وتطبيقي Music وSpotify عبر AppleScript على macOS، مثل Spotify وVLC وmpv.
- **الملفات** — الإنشاء والحذف وإعادة التسمية في مجلدات سطح المكتب والمستندات والتنزيلات والصور والفيديو والموسيقى، مجمّعة في ملخّصات قصيرة.
- **الجلسات** — الإقلاع وتسجيل الدخول والخروج والقفل والسكون والاستيقاظ وإيقاف التشغيل.

## ماذا تحصل عليه؟

- نظرة عامة يومية وأسبوعية وشهرية مع متوسطات ومخطط لإيقاع الأسابيع.
- **رؤى أسبوعية**: إجمالي الوقت مقارنة بالأسبوع الماضي، أكثر تطبيق وموقع وفئة استخداماً، ساعة الذروة، أطول جلسة، التبديل بين التطبيقات، استخدام الليل، تقدّم الأهداف، وسلاسل الالتزام اليومية بالحدود، مع خريطة نشاط 7×24 وقائمة نشاط أسبوعية سريعة التمرير.
- **أهداف أسبوعية** للتطبيقات والمواقع والفئات بحدّ أقصى أو أدنى تظهر كبطاقات تقدّم في الرؤى، مع ملاحظات مراجعة أسبوعية قابلة للتعديل تُصدَّر مع تقرير CSV.
- **بياناتك ملكك**: نسخة احتياطية من SQLite بنقرة، وتصدير CSV وJSON لنطاق تاريخي، واستيراد JSON غير مُدمِّر (مع تجاهل المكررات)، واستعادة بتأكيد من نسخة مُتحقَّق منها (مع حفظ نسخة جانبية أولاً)، ومدة احتفاظ بالسجلات 3/6/12 شهراً أو للأبد، مع إمكانية الحذف اليدوي، وتنبيه واضح عند تعذّر قراءة قاعدة البيانات.
- **جلسات تركيز** من الشريط العلوي بمدة 25 أو 45 أو 60 دقيقة مع إشعار عند الانتهاء.
- خط زمني للنشاط مع تصفية حسب الفترة وبحث.
- تقارير حسب الفئة والتطبيق والموقع والمسلسل أو الحلقة، وشجرة مسلسلات للبرامج والأفلام.
- حدود يومية لكل تطبيق أو موقع أو فئة مع جدولة اختيارية لأيام وأوقات محددة، وتنبيه عند بلوغ 80% من الحد، وتأجيل الإشعارات ساعة، وإشعارات محدودة التكرار لكل حد.
- فئات وأسماء مخصصة وقوائم للأرشفة والاستبعاد، كلها قابلة للتعديل من الإعدادات.
- واجهة عربية وإنجليزية مع صيغ جمع عربية وأرقام موحّدة، ومظهر فاتح أو داكن أو حسب النظام أو عالي التباين، وخيار التشغيل عند تسجيل الدخول.
- ملخصات سطح مكتب مجدولة يومياً (21:00) أو كل جمعة (21:00) تعرض أكثر التطبيقات والفئات استخداماً، مع زر لإلغاء تأجيل تنبيهات الحدود من الإعدادات.
- اختصارات لوحة مفاتيح شاملة: `Ctrl+1..4` للتنقل بين الصفحات، و`Ctrl+,` للإعدادات، و`F` لبدء/إيقاف التركيز، و`Esc` لإغلاق الإعدادات، مع تلميحات الاختصارات في الإعدادات. تم التحقق من واجهة Rune عبر AT-SPI مع Orca على GNOME 51 عبر `scripts/atspi-smoke.py`.

إغلاق النافذة يخفي راصد إلى شريط النظام أو شريط القوائم على جميع المنصات. على Linux تستمر خدمة الخلفية في جمع النشاط حتى بعد إغلاق راصد؛ وعلى Windows وmacOS يستمر المتتبّع داخل التطبيق في جمع النشاط حتى تختار **إنهاء راصد**.

## كيف يعمل المشروع؟

| الجزء | وظيفته |
|---|---|
| `rasid-core` | منطق التتبّع المشترك والتصنيف وقاعدة بيانات SQLite. |
| `rasid-daemon` | خدمة خلفية على D-Bus لنظام Linux: تراقب النافذة النشطة عبر أفضل واجهة خلفية متاحة لبيئة سطح المكتب، ووسائط MPRIS والملفات وجلسات logind. |
| `rasid-rune` | تطبيق سطح المكتب الأصلي المبني بـ [Rune](https://github.com/anomalyco/rune). على Linux يتصل بالخدمة عبر D-Bus ويعود إلى القراءة المباشرة من قاعدة البيانات عند غيابها؛ وعلى Windows وmacOS يستخدم قاعدة البيانات المحلية ويشغّل المتتبّع داخل التطبيق. وعلى المنصات الثلاث توجد أيقونة في شريط النظام أو شريط القوائم. |
| `packaging/` | ملف سطح المكتب والأيقونات ووحدة systemd وإضافة GNOME Shell باسم `rasid@saqr` وسكربت KDE KWin باسم `kwin-rasid` لنظام Linux. |

## البناء والتثبيت (Linux — أي بيئة سطح مكتب)

تحتاج إلى Rust 1.99.1 (المثبّت في `rust-toolchain.toml`)، والحزمتين `libxkbcommon0` و`libwayland-client0`، ومشغّل Vulkan أو مسار العرض البرمجي الاحتياطي في Rune. لا تحتاج إلى مكتبة خارجية لشريط النظام: يستخدم StatusNotifierItem عبر D-Bus.

```sh
./scripts/install.sh
```

يبني السكربت الملفين التنفيذيين للإصدار ويثبّتهما مع ملفات سطح المكتب في `~/.local`، ويكتب ملف التشغيل التلقائي وفق XDG (`~/.config/autostart/rasid.desktop`)، ويشغّل الخدمة للجلسة الحالية. كما يثبّت ملفات إضافة GNOME (ويفعّلها عند توفر `gnome-extensions`)، وعلى جلسات KDE/Plasma يثبّت سكربت `kwin-rasid` ويفعّله. لتحديث نسخة Git قائمة، نفّذ `./scripts/update.sh` (يسحب التغييرات ويعيد التثبيت ويعيد تشغيل الخدمة).

عند أول تشغيل يقوم التطبيق أيضاً بتثبيت إضافة GNOME أو سكربت KWin المضمّنين وتفعيلها، وتشغيل `rasid-daemon` عند الحاجة، وتسجيل التشغيل التلقائي وفق XDG. على GNOME تُفعَّل الإضافة بعد تسجيل الخروج والدخول مجدداً، ويُظهر راصد إشعاراً يذكّرك بذلك.

حزم Linux الجاهزة:
- **AppImage**: `chmod +x rasid-v2-linux-x86_64.AppImage && ./rasid-v2-linux-x86_64.AppImage`. محمول وغير معزول، ويستخدم مسار البيانات العادي وينسخ الخدمة المرفقة إلى `~/.local/share/rasid/bin/rasid-daemon` ليعمل التشغيل التلقائي بعد إغلاق الحزمة.
- **Flatpak**: `flatpak install --user ./rasid-v2-linux-x86_64.flatpak && flatpak run com.saqr.rasid`. معزول؛ البيانات في `~/.var/app/com.saqr.rasid/data/rasid/activity.db`، والمانيفست يمنح `--filesystem=home` ليتمكن التطبيق من تثبيت إضافة سطح المكتب والتشغيل التلقائي. الواجهات المدعومة داخل Flatpak هي X11 وGNOME وKDE (قد يحدّ العزل من Hyprland/Sway).

لبناء الحزم محلياً استخدم `./scripts/package-appimage.sh v2` و`./scripts/package-flatpak.sh v2` (راجع [docs/RELEASE.md](docs/RELEASE.md)).

ويمكنك البناء والتثبيت يدوياً أيضاً:

```sh
cargo build --release -p rasid-rune -p rasid-daemon
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor
cp target/release/rasid-rune target/release/rasid-daemon ~/.local/bin/
cp packaging/com.saqr.rasid.desktop ~/.local/share/applications/
cp -r packaging/icons/hicolor/* ~/.local/share/icons/hicolor/
~/.local/bin/rasid-daemon --install
```

يجرّب تتبّع النوافذ الواجهات الخلفية بالترتيب ويستخدم أول واجهة تعمل في جلستك:

| سطح المكتب | الواجهة الخلفية |
|---|---|
| GNOME | إضافة GNOME Shell باسم `rasid@saqr` |
| KDE Plasma (Wayland وX11) | سكربت KWin باسم `kwin-rasid` |
| Hyprland | مقبس Hyprland (مع `hyprctl` كبديل) |
| Sway | `$SWAYSOCK` عبر i3-ipc |
| XFCE وCinnamon وMATE وPlasma/X11 | خاصية X11 ‏`_NET_ACTIVE_WINDOW` |
| COSMIC | يعود إلى X11 عند توفر XWayland، وإلا يتوقف تتبّع النوافذ |

إعداد الخلفيات يدوياً (اختياري؛ يقوم التطبيق بذلك تلقائياً عند التشغيل): ثبّت إضافة GNOME عبر `cp -r packaging/rasid@saqr ~/.local/share/gnome-shell/extensions/ && gnome-extensions enable rasid@saqr` (واخرج من الجلسة ثم ادخل إن لم تُحمَّل الإضافة فوراً). على KDE انسخ `packaging/kwin-rasid` إلى `~/.local/share/kwin/scripts/kwin-rasid` وفعّل `kwin-rasid` من إعدادات النظام ← إدارة النوافذ ← سكربتات KWin. شغّل **راصد** من قائمة التطبيقات أو نفّذ `rasid-rune`.

تستخدم أيقونة شريط النظام StatusNotifierItem عبر D-Bus وتعمل على KDE وXFCE وCinnamon وMATE والأشرطة التي تدعم StatusNotifier مثل Waybar؛ أما GNOME فيحتاج إلى إضافة AppIndicator/KStatusNotifierItem لإظهارها. إغلاق النافذة يخفي راصد في شريط النظام؛ وإن لم تتوفر أيقونة لشريط النظام فإن تشغيل `rasid-rune` مرة أخرى يعيد النافذة الحالية. استخدم **التشغيل عند تسجيل الدخول** من الإعدادات (أو `rasid-daemon --install` / `--uninstall`) لتبديل ملف التشغيل التلقائي وفق XDG. ووحدة `packaging/rasid.service` لنظام systemd بديل للأنظمة التي لا تدعم التشغيل التلقائي وفق XDG (`After=default.target` و`WantedBy=default.target`)؛ لا تفعّل الوحدة وملف التشغيل التلقائي معاً.

للتأكد من أن الخدمة تعمل:

```sh
pgrep -a rasid-daemon
sqlite3 ~/.local/share/rasid/activity.db \
  "SELECT detail, datetime(start_time, 'unixepoch')
   FROM activity_logs WHERE event_type = 'system'
   ORDER BY id DESC LIMIT 10;"
```

## البناء والتشغيل (Windows 10/11)

تحتاج إلى Rust 1.99.1 (المثبّت في `rust-toolchain.toml`) وأدوات بناء C++ من MSVC (Visual Studio Build Tools مع حزمة Desktop development with C++).

```sh
cargo run -p rasid-rune
cargo build --release -p rasid-rune
```

الملف التنفيذي للإصدار هو `target\release\rasid-rune.exe`. لا توجد خدمة منفصلة على Windows: يتتبّع التطبيق نفسه النافذة النشطة ووقت الخمول وجلسات الوسائط وتغييرات الملفات وأحداث الجلسة، ويضيف أيقونة في شريط النظام لإعادة فتح النافذة أو إنهاء التطبيق. فعّل **التشغيل عند تسجيل الدخول** من الإعدادات لبدء راصد مع Windows.

## البناء والتشغيل (macOS 13+)

تحتاج إلى Rust 1.99.1 (المثبّت في `rust-toolchain.toml`) وأدوات Xcode Command Line Tools. للتطوير يعمل `cargo run -p rasid-rune`، لكن اختبار الإشعارات والتشغيل عند الدخول يتطلب حزمة `.app`:

```sh
cargo install --git https://github.com/anomalyco/rune --rev fe9b5cfd5409a32d66958d3ecad4645197ae2c75 rune-cli
rune bundle -p rasid-rune --bin rasid-rune --name راصد --id com.saqr.rasid \
  --version 2.0.0 --icon rasid-rune/assets/icon.png --min-macos 13.0 \
  --usage NSAppleEventsUsageDescription="يقرأ راصد اسم المقطع الحالي من Music وSpotify." \
  --format app --sign-identity - --out-dir target/bundle
```

لا توجد خدمة منفصلة على macOS: يتتبّع التطبيق النافذة النشطة (عناوين النوافذ تحتاج صلاحية Accessibility من إعدادات النظام ← الخصوصية والأمان ← إمكانية الوصول)، ووقت الخمول، وتشغيل Music/Spotify عبر AppleScript (صلاحية Automation)، والملفات وأحداث الجلسة، مع أيقونة في شريط القوائم. الإشعارات تعمل فقط عند تشغيل حزمة `.app`، والتشغيل عند الدخول يتطلب macOS 13+ وحزمة `.app`. بقية مشغّلات الوسائط تُقرأ عبر عناوين نوافذها.

## أين توجد بياناتك؟

- قاعدة البيانات على Linux: `~/.local/share/rasid/activity.db` (Flatpak: `~/.var/app/com.saqr.rasid/data/rasid/activity.db`)
- قاعدة البيانات على Windows: `%LOCALAPPDATA%\rasid\activity.db`
- قاعدة البيانات على macOS: `~/Library/Application Support/rasid/activity.db`
- سجلات الخدمة (Linux): سجلات جلسة الخدمة المشغّلة تلقائياً، أو `journalctl --user -u rasid.service` عند استخدام وحدة systemd

للنسخ الاحتياطي انسخ ملف قاعدة البيانات، وللبدء من جديد أوقف الخدمة واحذف الملف.

## الخصوصية

راصد لا يتصل بأي خادم ولا يحتوي على أدوات تحليل. اتصال D-Bus (على Linux) وقاعدة بيانات SQLite محليان بالكامل على جهازك.

## المساهمة

الأخطاء والإصلاحات الصغيرة مرحّب بها. للتغييرات الأكبر افتح مشكلة أولاً حتى نتفق على الاتجاه. راجع [CONTRIBUTING.md](CONTRIBUTING.md) لخطوات التطوير والاختبار.

## الترخيص

[MIT](LICENSE) © 2026 سيد صقر.
