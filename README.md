# TheHole Tunnel

Linux x86_64 · Rust · H2, QUIC, WSS · TCP and UDP port forwarding · Gozar integration

[راهنمای فارسی](https://theholecore.github.io/fa/docs/tunnel/quick-start) · [English docs](https://theholecore.github.io/docs/tunnel/quick-start) · [Releases](https://github.com/theholecore/thehole-tunnel/releases) · [Lab results](BENCHMARKS.md)

## نصب روی هر دو سرور

```bash
curl -fsSL https://raw.githubusercontent.com/theholecore/thehole-tunnel/main/install.sh | sudo bash
```

برای نصب آفلاین، [نصاب تک‌فایلی](https://github.com/theholecore/thehole-tunnel/releases/latest/download/tht-install.sh) را بگیرید و با `sudo bash tht-install.sh` اجرا کنید. فایل‌های هر نسخه و SHA256SUMS در [انتشارها](https://github.com/theholecore/thehole-tunnel/releases) قرار دارند.

۱. برای مدیریت از گذر، قبل از ساخت تانل روی هر دو سرور `sudo tht panel` را بزنید و نشانی HTTPS پنل و کلید همان نود را وارد کنید. گذر باید از ثبت تانل CLI پشتیبانی کند. برای اجرای مستقل از این مرحله عبور کنید.

۲. روی سرور اول `sudo tht create` را اجرا کنید. در حالت معکوس IP ورودی و پورت‌ها را وارد کنید. مثال `8080:9000` پورت ۸۰۸۰ ورودی را به ۹۰۰۰ روی مقصد متصل می‌کند. پیش‌فرض ورودی فقط روی `127.0.0.1` است.

۳. ترمینال اول را باز نگه دارید. روی سمت دوم `sudo tht addtunnel` بزنید و لینک محرمانهٔ `thehole://` را بچسبانید. پس از بررسی پورت‌ها تأیید کنید. لینک برای یک اتصال اولیه ساخته می‌شود و به‌صورت پیش‌فرض ۱۰ دقیقه اعتبار دارد.

۴. وضعیت را با `sudo tht status` ببینید. تانل مدیریت‌شده پس از تأیید هر دو نود در فهرست تانل‌های گذر قرار می‌گیرد. برای انتقال تانل مستقل قدیمی به گذر بعد از اتصال هر دو نود روی هر سمت `sudo tht adopt NAME` بزنید. انتقال اجرای مستقل را متوقف می‌کند.

پورت پیش‌فرض لینک ۷۴۴۳ است. TCP برای راه‌اندازی لازم است. در حالت خودکار و QUIC دسترسی UDP هم لازم است. فقط دسترسی موردنیاز همتا را مجاز کنید.

[راهنمای کامل گذر و رفع مشکل](https://theholecore.github.io/fa/docs/tunnel/gozar) · [راهنمای مهاجرت و بازگشت](https://theholecore.github.io/fa/docs/tunnel/backpack)

## BackPack

برای نگه داشتن سرور BackPack، روی سرور دوم موتور BackPack لازم است. اگر نصب نیست، این فرمان نسخهٔ ۲٫۲٫۰ را از انتشار رسمی آن دانلود می‌کند و SHA256 بسته را بررسی می‌کند.

```bash
curl -fsSL https://raw.githubusercontent.com/theholecore/thehole-tunnel/main/install.sh | sudo bash -s -- --with-backpack addtunnel
```

لینک `backpack://` را فقط از سرور مورداعتماد بگیرید. TheHole بعد از تأیید لینک را به `backpack addtunnel` می‌دهد. در این حالت سرویس تحت مدیریت BackPack است و لینک موقتاً در آرگومان فرایند آن قرار می‌گیرد.

برای مهاجرت پورت‌ها به TheHole، روی شنونده `sudo tht addtunnel --migrate` بزنید و لینک قبلی را وارد کنید. پورت‌های اشغال‌شده باید آزاد باشند. با `--endpoint IP:PORT` می‌توانید آدرس و پورت جدید لینک را تعیین کنید. روی سمت دوم لینک **جدید** را با `sudo tht addtunnel` وارد کنید. این روش پورت‌های قابل تبدیل TCP و UDP را منتقل می‌کند. تنظیمات رابط شبکه، کلیدها و روش انتقال اختصاصی BackPack منتقل نمی‌شوند.

## آیا می‌توان BackPack را جایگزین کرد؟

برای نگاشت‌های محلی TCP و UDP تا ۳۲ مورد، ابتدا روی پورت آزاد آزمایش کنید. هر پروتکل جداگانه شمرده می‌شود. در تست محلی لینک BackPack نسخهٔ ۲، موتور رسمی BackPack در هر دو سمت اجرا شد. مهاجرت مستقیم و معکوس هم با یک جفت تازهٔ TheHole برای TCP و UDP تأیید شد.

در [آزمایش مقایسه‌ای](https://theholecore.github.io/fa/docs/tunnel/benchmarks) مصرف حافظهٔ TheHole در انتقال داده کمتر بود. با تأخیر و افت شبیه‌سازی‌شده، BackPack روی WSS سرعت بیشتری داشت و پس از قطع اجباری در QUIC سریع‌تر برگشت. آزمایش محلی بود و سرعت مسیر ایران و خارج را تعیین نمی‌کند.

## Quick start

Run the installer on both Linux x86_64 hosts. Use `sudo tht` for the Persian menu or the CLI commands below. For Gozar management, first run `sudo tht panel` on both hosts with each node's own key and the same HTTPS panel URL. Use one controller per node. A compatible Gozar server with CLI enrollment is required.

- Start with `sudo tht create` on the listening host. Keep it open until pairing completes.
- Run `sudo tht addtunnel` on the other host and paste the private one-time link. Review the ports before confirming.
- Check `sudo tht status`. With systemd, the installer provides automatic startup. Without systemd, keep the foreground processes running.
- Use `sudo tht addtunnel --inspect` to preview a BackPack setup link. Direct application uses the installed BackPack engine. To switch both hosts to TheHole, use `sudo tht addtunnel --migrate` on the new listener and pair the other side using the new TheHole link.

## Compatibility and measurements

Direct link handoff runs BackPack on both ends. Native migration creates a new pair with up to 32 individual local TCP or UDP mappings. Treat a full replacement as unverified. In our single-host lab, TheHole used less memory in paired bulk tests. BackPack delivered higher WSS throughput under impairment and recovered faster after a forced QUIC dialer restart. No live Iran–abroad throughput was measured.

[BackPack migration](https://theholecore.github.io/docs/tunnel/backpack) · [Gozar enrollment](https://theholecore.github.io/docs/tunnel/gozar) · [Interactive comparison](https://theholecore.github.io/docs/tunnel/benchmarks) · [Raw results](benchmarks/v0.5.0.json)

## Reporting problems

Include versions, direction, transport and a redacted error in a [new issue](https://github.com/theholecore/thehole-tunnel/issues/new/choose). Keep setup links, node keys, tokens and configuration files private. در گزارش عمومی، لینک، توکن، کلید نود، IP و فایل تنظیمات را حذف کنید.

This repository distributes the installer and Linux release binaries. The panel and private node configurations are separate.
