# TheHole Tunnel

Linux x86_64 · [v0.7.0](https://github.com/theholecore/thehole-tunnel/releases/tag/v0.7.0) · Rust · TCP, TCPMUX, H2, QUIC, WSS · TCP and UDP port forwarding · Gozar integration

[راهنمای فارسی](https://theholecore.github.io/fa/docs/tunnel/quick-start) · [English docs](https://theholecore.github.io/docs/tunnel/quick-start) · [Releases](https://github.com/theholecore/thehole-tunnel/releases) · [Field results](BENCHMARKS.md)

## نصب روی هر دو سرور

```bash
curl -fsSL https://raw.githubusercontent.com/theholecore/thehole-tunnel/main/install.sh | sudo bash
```

برای نصب آفلاین، [نصاب تک‌فایلی](https://github.com/theholecore/thehole-tunnel/releases/latest/download/tht-install.sh) را بگیرید و با `sudo bash tht-install.sh` اجرا کنید. فایل‌های هر نسخه و SHA256SUMS در [انتشارها](https://github.com/theholecore/thehole-tunnel/releases) قرار دارند.

۱. برای مدیریت از گذر، قبل از ساخت تانل روی هر دو سرور `sudo tht panel` را بزنید و نشانی HTTPS پنل و کلید همان نود را وارد کنید. گذر باید از ثبت تانل CLI پشتیبانی کند. برای اجرای مستقل از این مرحله عبور کنید.

۲. روی سرور اول `sudo tht create` را اجرا کنید. در حالت معکوس IP ورودی و پورت‌ها را وارد کنید. مثال `8080:9000` پورت ۸۰۸۰ ورودی را به ۹۰۰۰ روی مقصد متصل می‌کند. پیش‌فرض ورودی فقط روی `127.0.0.1` است.

۳. ترمینال اول را باز نگه دارید. روی سمت دوم `sudo tht addtunnel` بزنید و لینک محرمانهٔ `thehole://` را بچسبانید. پس از بررسی پورت‌ها تأیید کنید. لینک برای یک اتصال اولیه ساخته می‌شود و به‌صورت پیش‌فرض ۱۰ دقیقه اعتبار دارد.

۴. وضعیت را با `sudo tht status` ببینید. تانل مدیریت‌شده پس از تأیید هر دو نود در فهرست تانل‌های گذر قرار می‌گیرد. برای انتقال تانل مستقل قدیمی به گذر بعد از اتصال هر دو نود روی هر سمت `sudo tht adopt NAME` بزنید. انتقال اجرای مستقل را متوقف می‌کند.

پورت پیش‌فرض لینک ۷۴۴۳ است. TCP برای راه‌اندازی لازم است. برای انتقال TCP، TCPMUX، H2 و WSS این پورت TCP را باز نگه دارید. در حالت خودکار و QUIC دسترسی UDP هم لازم است. فقط دسترسی موردنیاز همتا را مجاز کنید.

[راهنمای کامل گذر و رفع مشکل](https://theholecore.github.io/fa/docs/tunnel/gozar) · [راهنمای مهاجرت و بازگشت](https://theholecore.github.io/fa/docs/tunnel/backpack)

## انتخاب روش و ارتقا به ۰٫۷

برای سرویس TCP روی یک پورت آزاد، دستور زیر را به‌جای `sudo tht create` روی شنونده اجرا کنید. آدرس نمونه را با نشانی قابل دسترس سرور اول عوض کنید. سمت دوم همان `sudo tht addtunnel` را اجرا می‌کند.

```bash
sudo tht create --name iran --endpoint 192.0.2.10:7443 --transport tcpmux --pool 2 --map 8080:9000
```

در TCPMUX چند جریان از اتصال‌های مشترک استفاده می‌کنند. برای UDP از Auto، QUIC یا H2 و WSS با تنظیم پیش‌فرض استفاده کنید. در نسخهٔ سازگار گذر می‌توانید سرعت، تأخیر، حافظه و CPU را ببینید و روی یک تانل آزمایشی بدون کاربر، روش‌های مختلف را بسنجید. آزمون انتخاب خودکار ممکن است مسیر را تا هشت دقیقه قطع و وصل کند.

برای ارتقا از ۰٫۵، از تنظیمات هر دو نود نسخهٔ پشتیبان بگیرید. در زمان نگهداری، نصاب عادی را روی هر دو طرف اجرا و سرویس‌های مرتبط را دوباره راه‌اندازی کنید. با `tht --version` نسخه را بررسی کنید. قابلیت آماده‌سازی نسخه با `--stage` مخصوص کنترلر ۰٫۶ روی systemd است. [راهنمای ارتقا و بازگشت](https://theholecore.github.io/fa/docs/tunnel/gozar)

## BackPack

برای نگه داشتن سرور BackPack، روی سرور دوم موتور BackPack لازم است. اگر نصب نیست، این فرمان نسخهٔ ۲٫۲٫۰ را از انتشار رسمی آن دانلود می‌کند و SHA256 بسته را بررسی می‌کند.

```bash
curl -fsSL https://raw.githubusercontent.com/theholecore/thehole-tunnel/main/install.sh | sudo bash -s -- --with-backpack addtunnel
```

لینک `backpack://` را فقط از سرور مورداعتماد بگیرید. TheHole بعد از تأیید لینک را به `backpack addtunnel` می‌دهد. در این حالت سرویس تحت مدیریت BackPack است و لینک موقتاً در آرگومان فرایند آن قرار می‌گیرد.

برای مهاجرت پورت‌ها به TheHole، روی شنونده `sudo tht addtunnel --migrate` بزنید و لینک قبلی را وارد کنید. پورت‌های اشغال‌شده باید آزاد باشند. با `--endpoint IP:PORT` می‌توانید آدرس و پورت جدید لینک را تعیین کنید. روی سمت دوم لینک **جدید** را با `sudo tht addtunnel` وارد کنید. این روش پورت‌های قابل تبدیل TCP و UDP را منتقل می‌کند. تنظیمات رابط شبکه، کلیدها و روش انتقال اختصاصی BackPack منتقل نمی‌شوند.

## آیا می‌توان BackPack را جایگزین کرد؟

برای نگاشت‌های محلی TCP و UDP تا ۳۲ مورد، ابتدا روی پورت آزاد آزمایش کنید. هر پروتکل جداگانه شمرده می‌شود. در تست محلی لینک BackPack نسخهٔ ۲، موتور رسمی BackPack در هر دو سمت اجرا شد. مهاجرت مستقیم و معکوس هم با یک جفت تازهٔ TheHole برای TCP و UDP تأیید شد.

در [آزمون ایران و ترکیه](BENCHMARKS.md) میانهٔ سرعت TCPMUX با سقف ۲ اتصال در سه دور ۱۸۳٫۳۰ مگابیت‌برثانیه بود. بازهٔ ۹۶٫۰۹ تا ۲۲۵٫۹۳ نشان می‌دهد نتیجه به شرایط مسیر حساس است. QUIC در این آزمایش پاسخ معتبر نداد. برای جایگزینی کامل، رفتار مسیر در ساعات شلوغ و بازیابی پس از قطعی را هم بسنجید و راه بازگشت را حفظ کنید.

## بررسی سلامت با `tht doctor`

`tht doctor` با `--file` پیکربندی و هویت را بررسی می‌کند و به endpointهای پلن وصل می‌شود؛ با `--target` یک مقصد TCP را از نظر دسترسی و کیفیت مسیر می‌سنجد. این دو را می‌توان با هم داد. این فرمان محلی و فقط‌خواندنی است: فایل‌ها یا سرویس‌های موجود را تغییر نمی‌دهد، تانل فعال را عوض نمی‌کند و کلید خصوصی را چاپ نمی‌کند. دست‌کم یکی از `--file` یا `--target` باید داده شود.

```bash
tht doctor --file ingress.json
tht doctor --target 203.0.113.10:7443 --attempts 15 --json
```

خروجی پیش‌فرض متنی است و با `--json` گزارش با ساختار پایدار شامل `version`، `tunnel_id`، `checks` و `path` چاپ می‌شود. اگر هیچ بررسی‌ای وضعیت `fail` نداشته باشد exit code صفر است؛ در غیر این صورت فرمان با exit code `1` خارج می‌شود. `--attempts` پیش‌فرض ۱۵ و در بازهٔ ۱ تا ۶۰ است و `--timeout-ms` مهلت هر اتصال TCP را تعیین می‌کند (پیش‌فرض ۱۰۰۰ میلی‌ثانیه و در بازهٔ ۱ تا ۶۰۰۰۰). اندازه‌گیری‌ها فقط کیفیت اتصال TCP را نشان می‌دهند و جای بررسی سرویس پشت تانل را نمی‌گیرند.

## Quick start

Run the installer on both Linux x86_64 hosts. Use `sudo tht` for the Persian menu or the CLI commands below. For Gozar management, first run `sudo tht panel` on both hosts with each node's own key and the same HTTPS panel URL. Use one controller per node. A compatible Gozar server with CLI enrollment is required.

- Start with `sudo tht create` on the listening host. Keep it open until pairing completes.
- Run `sudo tht addtunnel` on the other host and paste the private one-time link. Review the ports before confirming.
- Check `sudo tht status`. With systemd, the installer provides automatic startup. Without systemd, keep the foreground processes running.
- Use `sudo tht addtunnel --inspect` to preview a BackPack setup link. Direct application uses the installed BackPack engine. To switch both hosts to TheHole, use `sudo tht addtunnel --migrate` on the new listener and pair the other side using the new TheHole link.

## Transport and upgrades

For a TCP-only service, use the `--transport tcpmux --pool 2` example above with your listener address. TCP uses a separate TLS connection per stream. TCPMUX shares connections. For UDP mappings keep `auto`, QUIC, H2 or WSS at their default pool settings. See [transport selection](https://theholecore.github.io/docs/tunnel/quick-start) for limits.

Back up both nodes before upgrading from 0.5. Run the normal installer on both hosts during a maintenance window, restart the affected services and verify `tht --version` on each. Staging requires an existing 0.6 controller with systemd. The optional Gozar features require a compatible panel, distributed separately. Test automatic selection only on an idle, dedicated pair because it can interrupt traffic.

## Compatibility and measurements

Direct link handoff runs BackPack on both ends. Native migration creates a new pair with up to 32 individual local TCP or UDP mappings. In a short Iran–Türkiye test, TheHole 0.7 TCPMUX with a pool limit of two ranged from 96.09 to 225.93 Mbit/s across three verified rounds. QUIC produced no verified response on that route. Keep a fallback while you validate your own traffic and recovery needs.

[BackPack migration](https://theholecore.github.io/docs/tunnel/backpack) · [Gozar enrollment](https://theholecore.github.io/docs/tunnel/gozar) · [Interactive comparison](https://theholecore.github.io/docs/tunnel/benchmarks) · [Field data](benchmarks/v0.7.0.json)

## Reporting problems

Include versions, direction, transport and a redacted error in a [new issue](https://github.com/theholecore/thehole-tunnel/issues/new/choose). Keep setup links, node keys, tokens and configuration files private. در گزارش عمومی، لینک، توکن، کلید نود، IP و فایل تنظیمات را حذف کنید.

This repository contains the source, installer and Linux release binaries. The panel and private node configurations are separate.

## Building from source

This checkout includes the Rust source. With Rust 1.90 or newer:

```bash
cargo build --release --locked
sudo bash install-kit.sh --no-menu
```

`install.sh` installs the latest published release; `install-kit.sh` installs the binary built in this checkout.

## License

Licensed under the [GNU Affero General Public License v3.0](LICENSE).
