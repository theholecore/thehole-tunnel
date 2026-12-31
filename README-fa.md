<div dir="rtl">

<p align="center">
  <a href="https://github.com/theholecore/thehole-tunnel">
    <img src=".github/assets/banner.png" alt="thehole tunnel — تانل‌های رمزنگاری‌شده برای لینوکس" width="100%">
  </a>
</p>

<h1 align="center">thehole tunnel</h1>

<p align="center">
  <strong>تانل‌های TCP/UDP برای لینوکس با احراز هویت دوطرفه — TCP، TCPMUX، H2، QUIC و WSS — با یکپارچگی <a href="https://github.com/theholecore/gozar">گذر (Gozar)</a></strong>
</p>

<p align="center" dir="ltr">
  <a href="https://github.com/theholecore/thehole-tunnel/releases/latest">
    <img src="https://img.shields.io/github/v/release/theholecore/thehole-tunnel?style=flat-square&color=007BB5&label=release" alt="Latest Release">
  </a>
  <a href="https://github.com/theholecore/thehole-tunnel/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/theholecore/thehole-tunnel/ci.yml?event=pull_request&style=flat-square&label=CI" alt="CI">
  </a>
  <a href="https://theholecore.github.io/fa/">
    <img src="https://img.shields.io/badge/docs-theholecore.github.io-007BB5?style=flat-square" alt="Official Documentation">
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/theholecore/thehole-tunnel?style=flat-square&color=6E6E6E" alt="AGPL-3.0 License">
  </a>
  <a href="https://www.rust-lang.org">
    <img src="https://img.shields.io/badge/rust-edition%202024-F08700?style=flat-square&logo=rust&logoColor=white" alt="Rust Edition 2024">
  </a>
  <a href="#شروع-سریع">
    <img src="https://img.shields.io/badge/platforms-Linux%20x86__64-6E6E6E?style=flat-square" alt="Platforms: Linux x86_64">
  </a>
  <a href="https://github.com/theholecore/gozar">
    <img src="https://img.shields.io/badge/panel-Gozar-007BB5?style=flat-square" alt="Paired Panel">
  </a>
  <a href="https://github.com/theholecore/thehole-tunnel">
    <img src="https://img.shields.io/github/stars/theholecore/thehole-tunnel?style=flat-square&color=6E6E6E" alt="GitHub Stars">
  </a>
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>فارسی</strong> · <a href="https://theholecore.github.io/fa/">وب‌سایت و مستندات</a> · <a href="https://github.com/theholecore/thehole-tunnel/releases">انتشارها</a> · <a href="BENCHMARKS.md">نتیجهٔ آزمون‌ها</a>
</p>

---

## فهرست مطالب

- [معرفی](#معرفی)
- [ویژگی‌ها](#ویژگی‌ها)
- [شروع سریع](#شروع-سریع)
- [یکپارچگی با Gozar](#یکپارچگی-با-gozar)
- [انتخاب روش انتقال](#انتخاب-روش-انتقال)
- [ارتقا](#ارتقا)
- [انتقال از BackPack](#انتقال-از-backpack)
- [سازگاری و بنچمارک‌ها](#سازگاری-و-بنچمارک‌ها)
- [بررسی سلامت](#بررسی-سلامت)
- [ساخت از سورس](#ساخت-از-سورس)
- [گزارش مشکل](#گزارش-مشکل)
- [لایسنس](#لایسنس)

---

## معرفی

**thehole tunnel** (`tht`) یک موتور تانل تک‌فایلی و memory-safe نوشته‌شده با Rust برای Linux x86_64 است. این ابزار دو میزبان را با TLS 1.3 و احراز هویت دوطرفه به هم وصل می‌کند و سرویس‌های TCP و UDP را روی `tcp`، `tcpmux`، `h2`، `wss`، `quic` یا `auto` عبور می‌دهد.

می‌توانید آن را مستقل و با فایل‌های پیکربندی خصوصی و لینک‌های جفت‌سازی یک‌بارمصرف اجرا کنید، یا از [گذر](https://github.com/theholecore/gozar) مدیریتش کنید. در حالت مدیریت‌شده هر نود با کلید اختصاصی خودش و همان مدل allow-list کم‌دسترسی وصل می‌شود. پنل در مسیر داده نیست و برای مدیریت از پنل، نسخهٔ سازگار گذر با ثبت CLI لازم است.

---

## ویژگی‌ها

- **احراز هویت متقابل** — TLS 1.3 با هویت جداگانه برای هر نود؛ کلید خصوصی هرگز از نود خارج نمی‌شود.
- **چند روش انتقال** — `tcp`، `tcpmux`، `h2`، `wss`، `quic` و `auto`.
- **فورواردینگ انعطاف‌پذیر** — حالت مستقیم یا معکوس، تا ۳۲ نگاشت TCP/UDP، پورت‌های پشتیبان، تعادل بار گردشی، گروه‌های لینک با اولویت و اتصال‌های آماده.
- **مستقل یا مدیریت‌شده** — منوی فارسی، لینک‌های یک‌بارمصرف `thehole://`، سرویس‌های systemd و همگام‌سازی عامل گذر.
- **سازگاری با BackPack** — ورود و مهاجرت نگاشت‌های پورت بدون انتقال کلیدهای خصوصی یا روش‌های اختصاصی رابط شبکه.
- **ابزارهای عملیاتی** — تشخیص `tht doctor`، نصب‌کنندهٔ آفلاین، checksumهای انتشار و وضعیت سازگار با Prometheus در گذر.

---

## شروع سریع

نصاب را روی هر دو میزبان Linux x86_64 اجرا کنید:

```bash
curl -fsSL https://raw.githubusercontent.com/theholecore/thehole-tunnel/main/install.sh | sudo bash
```

برای نصب آفلاین، [نصاب تک‌فایلی](https://github.com/theholecore/thehole-tunnel/releases/latest/download/tht-install.sh) را بگیرید و با `sudo bash tht-install.sh` اجرا کنید. فایل‌های هر نسخه و `SHA256SUMS` در [انتشارها](https://github.com/theholecore/thehole-tunnel/releases) قرار دارند.

۱. **مدیریت اختیاری از گذر:** پیش از ساخت تانل، روی هر دو میزبان `sudo tht panel` را اجرا کنید و نشانی HTTPS پنل و کلید اختصاصی همان نود را وارد کنید. گذر باید از ثبت تانل CLI پشتیبانی کند. برای اجرای مستقل از این مرحله عبور کنید.

۲. **روی میزبان اول:** `sudo tht create` را اجرا کنید. در حالت معکوس، IP ورودی و پورت‌ها را وارد کنید. مثلاً نگاشت `8080:9000` پورت ورودی `8080` را به پورت `9000` روی مقصد وصل می‌کند. ورودی پیش‌فرض فقط روی `127.0.0.1` گوش می‌دهد.

۳. **روی میزبان دوم:** ترمینال اول را باز نگه دارید و `sudo tht addtunnel` را اجرا کنید. لینک خصوصی `thehole://` را بچسبانید و پس از بررسی، پورت‌ها را تأیید کنید. لینک برای یک اتصال اولیه ساخته می‌شود و به‌طور پیش‌فرض ۱۰ دقیقه اعتبار دارد.

۴. **بررسی وضعیت:** `sudo tht status` را اجرا کنید. تانل‌های مدیریت‌شده پس از تأیید هر دو نود در گذر دیده می‌شوند. برای انتقال پروفایل‌های مستقل قدیمی، روی هر دو سمت `sudo tht adopt NAME` را بزنید؛ این کار اجرای مستقل را متوقف می‌کند.

پورت پیش‌فرض لینک `7443` است. TCP برای راه‌اندازی لازم است. برای TCP، TCPMUX، H2 و WSS این پورت TCP را باز نگه دارید. `auto` و QUIC به دسترسی UDP هم نیاز دارند. فقط دسترسی موردنیاز همتا را مجاز کنید.

[راهنمای کامل گذر و رفع مشکل](https://theholecore.github.io/fa/docs/tunnel/gozar) · [راهنمای مهاجرت از BackPack](https://theholecore.github.io/fa/docs/tunnel/backpack) · [شروع سریع](https://theholecore.github.io/fa/docs/tunnel/quick-start)

---

## یکپارچگی با Gozar

- پیش از ساخت تانل روی هر دو میزبان `sudo tht panel` را اجرا کنید. هر سمت کلید اختصاصی نود خودش را در ورودی مخفی دریافت می‌کند.
- در هر دو نود از یک نشانی HTTPS پنل استفاده کنید؛ برای هر نود یک کنترلر لازم است.
- تانل‌هایی که با `create` و `addtunnel` ساخته می‌شوند، بعد از اتصال هر دو نود به‌طور خودکار ثبت می‌شوند.
- برای انتقال پروفایل مستقل موجود به گذر، روی هر دو سمت `sudo tht adopt NAME` را اجرا کنید.
- عامل‌های مدیریت‌شده قوانین allow-list محلی خود را حفظ می‌کنند. اگر کنترلر بیش از ۶۰ ثانیه در دسترس نباشد، تانل‌های مدیریت‌شده متوقف می‌شوند.

پنل گذر نقش کنترل‌پلین را دارد؛ ترافیک تانل مستقیماً بین دو نود منتقل می‌شود.

---

## انتخاب روش انتقال

| روش | کاربرد | مقدار `--pool` |
|---|---|---|
| `tcp` | یک اتصال TLS برای هر جریان TCP؛ اتصال‌های آماده زمان شروع جریان را کم می‌کنند. | ۱ تا ۸ یا ۰ برای تنظیم خودکار |
| `tcpmux` | چند جریان TCP روی اتصال‌های مشترک TLS با قاب‌بندی HTTP/2 و ALPN اختصاصی. | ۱ تا ۸ یا ۰ برای تنظیم خودکار |
| `h2` / `wss` | اتصال تکی برای TCP و UDP، یا چند اتصال برای پورت‌های TCP. | ۰ یا ۱ برای حالت تکی؛ ۲ تا ۸ برای حالت موازی |
| `auto` / `quic` | نگاشت TCP و UDP. | فقط ۰ |

در TCP و TCPMUX سقف پیش‌فرض ۶ و در حالت `--lean` معادل ۲ است. عامل با حداکثر دو اتصال آماده شروع می‌کند، متناسب با بار اتصال اضافه می‌کند و پس از دورهٔ بیکاری به‌تدریج از آن‌ها کم می‌کند. در TCP، تعداد اتصال‌های فعال می‌تواند از `--pool` بیشتر باشد. تعداد جریان‌های هم‌زمان را با `--limit` کنترل کنید. روی نود کوچک از سقف ۲ و روی مسیر پرترافیک از ۴ شروع کنید و بر اساس نرخ و RSS تصمیم بگیرید.

---

## ارتقا

پیش از ارتقا از ۰٫۵، از هر دو نود پشتیبان بگیرید. در زمان نگهداری نصاب عادی را روی هر دو طرف اجرا و سرویس‌های مرتبط را دوباره راه‌اندازی کنید و با `tht --version` نسخه را در هر نود بررسی کنید. آماده‌سازی با `--stage` به کنترلر موجود ۰٫۶ روی systemd نیاز دارد. آزمون انتخاب خودکار را فقط روی یک جفت بیکار و اختصاصی انجام دهید، چون ممکن است مسیر را قطع و وصل کند. قابلیت‌های اختیاری گذر به پنل سازگار نیاز دارند که جداگانه توزیع می‌شود.

---

## انتقال از BackPack

برای نگه داشتن سرور BackPack، روی میزبان دوم موتور BackPack لازم است. اگر نصب نیست، فرمان زیر نسخهٔ ۲٫۲٫۰ را از انتشار رسمی آن دانلود می‌کند و SHA-256 بسته را بررسی می‌کند:

```bash
curl -fsSL https://raw.githubusercontent.com/theholecore/thehole-tunnel/main/install.sh | sudo bash -s -- --with-backpack addtunnel
```

لینک `backpack://` را فقط از سرور مورداعتماد بگیرید. TheHole پس از تأیید، لینک را به `backpack addtunnel` می‌دهد. در این حالت سرویس تحت مدیریت BackPack است و لینک موقتاً در آرگومان فرایند آن قرار می‌گیرد.

برای مهاجرت پورت‌ها به TheHole، روی شنونده `sudo tht addtunnel --migrate` را اجرا کنید و لینک قبلی را وارد کنید. پورت‌های اشغال‌شده باید ابتدا آزاد باشند. با `--endpoint IP:PORT` می‌توانید آدرس و پورت جدید لینک را تعیین کنید. روی سمت دوم لینک **جدید** را با `sudo tht addtunnel` وارد کنید. این مهاجرت پورت‌های قابل‌تبدیل TCP و UDP را منتقل می‌کند؛ تنظیمات رابط شبکه، کلیدها و روش‌های اختصاصی BackPack منتقل نمی‌شوند.

برای دیدن پیش‌نمایش لینک بدون اعمال آن، `sudo tht addtunnel --inspect` را اجرا کنید.

---

## سازگاری و بنچمارک‌ها

برای نگاشت‌های محلی TCP و UDP (تا ۳۲ مورد)، ابتدا روی پورت آزاد آزمایش کنید. هر پروتکل جداگانه شمرده می‌شود. در آزمون محلی لینک BackPack نسخهٔ ۲، موتور رسمی BackPack در هر دو سمت اجرا شد. مهاجرت مستقیم و معکوس هم با یک جفت تازهٔ TheHole برای TCP و UDP تأیید شد.

در [آزمون ایران و ترکیه](BENCHMARKS.md)، میانهٔ سرعت TCPMUX با سقف ۲ اتصال در سه دور **۱۸۳٫۳۰ مگابیت‌برثانیه** بود. بازهٔ ۹۶٫۰۹ تا ۲۲۵٫۹۳ نشان می‌دهد نتیجه به شرایط مسیر حساس است. QUIC در این آزمایش پاسخ معتبر نداد. پیش از جایگزینی کامل، رفتار ساعات شلوغ و بازیابی پس از قطعی را بسنجید و راه بازگشت را حفظ کنید. دادهٔ خام در [`benchmarks/v0.7.0.json`](benchmarks/v0.7.0.json) است.

---

## بررسی سلامت

`tht doctor` با `--file` پیکربندی و هویت را بررسی می‌کند و به endpointهای پلن وصل می‌شود؛ با `--target` دسترسی و کیفیت مسیر TCP به یک مقصد را می‌سنجد. این دو را می‌توان با هم داد. این فرمان محلی و فقط‌خواندنی است: فایل‌ها یا سرویس‌های موجود را تغییر نمی‌دهد، تانل فعال را عوض نمی‌کند و کلید خصوصی را چاپ نمی‌کند. دست‌کم یکی از `--file` یا `--target` باید داده شود.

```bash
tht doctor --file ingress.json
tht doctor --target 203.0.113.10:7443 --attempts 15 --json
```

خروجی پیش‌فرض متنی است و با `--json` گزارش با ساختار پایدار شامل `version`، `tunnel_id`، `checks` و `path` چاپ می‌شود. اگر هیچ بررسی‌ای وضعیت `fail` نداشته باشد exit code صفر است؛ در غیر این صورت فرمان با exit code `1` خارج می‌شود. `--attempts` پیش‌فرض ۱۵ و در بازهٔ ۱ تا ۶۰ است و `--timeout-ms` مهلت هر اتصال TCP را تعیین می‌کند (پیش‌فرض ۱۰۰۰ میلی‌ثانیه و در بازهٔ ۱ تا ۶۰۰۰۰). اندازه‌گیری‌ها فقط کیفیت اتصال TCP را نشان می‌دهند و جای بررسی سرویس پشت تانل را نمی‌گیرند.

---

## ساخت از سورس

این مخزن سورس Rust را شامل می‌شود و به Rust 1.90 یا جدیدتر نیاز دارد:

```bash
cargo build --release --locked
sudo bash install-kit.sh --no-menu
```

`install.sh` آخرین نسخهٔ منتشرشده را نصب می‌کند؛ `install-kit.sh` باینری ساخته‌شده در همین چک‌اوت را نصب می‌کند. برای ساخت محلی آرشیو انتشار، آرشیو سورس، نصاب و checksumها:

```bash
python3 scripts/package.py target/release/thehole-tunnel dist
```

[ورک‌فلوی انتشار](.github/workflows/release.yml) هنگام اجرای دستی همین مرحلهٔ بسته‌بندی را انجام می‌دهد.

---

## گزارش مشکل

نسخه‌ها، جهت، روش انتقال و خطای پاک‌سازی‌شده را در [یک issue تازه](https://github.com/theholecore/thehole-tunnel/issues/new/choose) بنویسید. لینک‌های راه‌اندازی، کلیدهای نود، توکن‌ها، نشانی‌های IP و فایل‌های تنظیمات را خصوصی نگه دارید.

این مخزن شامل سورس، نصاب و باینری‌های انتشار لینوکس است. پنل و پیکربندی‌های خصوصی نودها جدا هستند.

---

## لایسنس

منتشرشده تحت [لایسنس GNU Affero General Public License v3.0](LICENSE).

</div>
