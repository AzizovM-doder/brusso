# Brusso

Клиенти desktop барои API бо Rust, мувофиқ бо файлҳои `.bru`-и Bruno.

## Ҳолат: Phase 1, 2 ва 3

| Crate | Чӣ мекунад |
|---|---|
| `crates/brusso-bru` | Parser ва serializer-и `.bru` (request ва environment), навсозии файл бе талаф |
| `crates/brusso-http` | `{{var}}`, сохтани request, иҷро бо `reqwest`/`tokio` |
| `crates/brusso-ui` | Барномаи desktop бо `gpui =0.3.0` ва `gpui-component =1.2.0` |

## Насб ва оғоз (Linux)

Rust 1.85 ё навтар лозим аст. Ман танҳо бо Rust 1.100 дар Ubuntu 24.04 санҷидам.

Ubuntu / Debian:

```bash
sudo apt install build-essential pkg-config cmake libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
  libfontconfig-dev libfreetype-dev libvulkan1 mesa-vulkan-drivers
```

Fedora (номи пакетҳо санҷида нашудааст):

```bash
sudo dnf install gcc gcc-c++ pkgconf-pkg-config cmake libxkbcommon-devel \
  libxkbcommon-x11-devel wayland-devel libxcb-devel libX11-devel \
  fontconfig-devel freetype-devel vulkan-loader mesa-vulkan-drivers
```

Сохтан ва кушодан:

```bash
cargo build --release -p brusso-ui
./target/release/brusso examples/demo-collection
```

Бори аввал build дар 4 ядро тақрибан 8 дақиқа гирифт. Агар RAM нарасад,
`-j 2`-ро илова кунед.

Дар demo environment-и `demo`-ро интихоб кунед (боло, тарафи рост). Он ба
`jsonplaceholder.typicode.com` мефиристад, ки server-и санҷишии оммавӣ аст.

## UI: чӣ кор мекунад

- Кушодани папкаи collection (аз меню ё `brusso <папка>`), дарахти `.bru`.
- Environment, методҳо, URL (Enter мефиристад), Params (query ва path),
  Body (json, text, xml, multipartForm), Headers, Auth (basic, bearer, apikey),
  Vars.
- Send ва Cancel; status, `ms`, андоза, JSON-и формат кардашуда, Headers,
  Timeline.
- Мавзӯи равшан ва торик.
- `Ctrl+S` ё тугмаи **Save**: нигоҳ доштани request-и кушода ба файл.
- `Ctrl+Enter`: фиристодани request-и кушода аз ҳар ҷо.
- Бастани тиреза бо тағйироти нигоҳнадошта: **Cancel**, **Close without
  saving** ё **Save and close**.

## Form-data (`multipartForm`)

Дар **Body** → **multipartForm**: майдонҳои **Text** ва **File**, checkbox барои
фаъол/ғайрифаъол, Content-Type (холӣ бошад, барои файл аз рӯи васеъшавӣ муайян
мешавад).

- **Browse…** файл интихоб мекунад. Дар Linux барои он `xdg-desktop-portal`
  лозим аст; агар набошад, роҳи файлро дастӣ нависед.
- Чанд файл дар як майдон бо `|` ҷудо мешавад (`a.png|b.png`).
- Роҳи нисбӣ аз папкаи collection ҳисоб мешавад. Файли дохили collection ҳамчун
  роҳи нисбӣ нигоҳ дошта мешавад.
- Мисли Bruno, `{{var}}` дар қимат ва роҳи файл кор мекунад, дар номи майдон не.
- Файлҳо ҳангоми фиристодан пурра ба RAM хонда мешаванд.
- `.bru`-и collection-и бегона метавонад файли берун аз папкаро нишон диҳад.
  Пеш аз **Send** роҳи файлҳоро бинед.

## Нигоҳ доштан чӣ гуна кор мекунад

- Блокҳое, ки тағйир надодаед (аз ҷумла номаълумҳо), байт ба байт мемонанд.
- Блоки тағйирёфта аз нав навишта мешавад: сатрҳои холӣ ва фосилаҳои дохили
  он ба шакли оддии Bruno меоянд.
- Матни нав пеш аз навиштан аз нав parse карда мешавад. Агар он ба request-и
  экран баробар набошад, файл даст намехӯрад ва хато нишон дода мешавад.
- Навиштан atomic аст: аввал файли муваққатӣ, баъд rename. Permissions ва
  symlink нигоҳ дошта мешаванд.
- Агар барномаи дигар файлро тағйир дода ё нест карда бошад, Brusso навишта
  намешавад, то шумо **Overwrite file** ё **Discard my edits and reload**-ро
  интихоб кунед.
- Файли read-only навишта намешавад.

## UI: ҳанӯз нест

- Агар барнома бо сигнал (масалан `kill`) ё ҳангоми баромадан аз система
  қатъ шавад, пурсиши тағйироти нигоҳнадошта намебарояд.
- Танҳо request нигоҳ дошта мешавад; environment-ҳо аз UI таҳрир намешаванд.
- Майдонҳои яксатра сатри навро нишон намедиҳанд. Қимати бисёрсатра нигоҳ
  дошта мешавад, то худи ҳамон майдонро тағйир надиҳед.
- Тугмаҳои Runner ва Settings ғайрифаъоланд.
- Script, Assert ва Tests танҳо хонда мешаванд, иҷро намешаванд.
- Мавзӯъ дар оғоз ҳамеша равшан аст ва интихоб нигоҳ дошта намешавад; рӯйхати
  папкаҳои охирин низ.
- Рангҳо ба Bruno наздиканд, вале аз код ё файлҳои Bruno гирифта нашудаанд, пас
  тарҳ 1:1-и дақиқ нест.

## Суръат ва RAM

Release build, Ubuntu 24.04, 4 vCPU Intel Xeon 2.30 GHz, X11-и виртуалӣ
(Xvfb 1280x800), бе GPU (Vulkan-и software, lavapipe), demo collection.

| Чӣ | Натиҷа |
|---|---|
| Оғоз, бори аввал (page cache тоза), 5 маротиба | 305–365 ms |
| Оғоз, такрорӣ, 10 маротиба | 125–145 ms |
| RAM (PSS) баъд аз 30 сония бекорӣ | 147 MB |
| RAM (PSS) баъд аз як request | 161 MB |
| CPU дар бекорӣ | тақрибан 0.6% |
| Ҳаҷми binary | 45 MB |

Вақти оғоз: аз `exec` то пайдо шудани матни sidebar дар экран. Аз RAM тақрибан
60 MB ба `libLLVM` ва lavapipe рост меояд, ки танҳо барои software rendering
лозиманд. Дар Wayland ва GPU-и ҳақиқӣ чен карда нашудааст.

## Санҷиш

```bash
cargo test -p brusso-bru
cargo test -p brusso-http
cargo test -p brusso-ui
```

Тестҳо ба интернет намебароянд: server-и санҷишӣ дар `127.0.0.1` кор мекунад.
(Бори аввал cargo crate-ҳоро аз crates.io мегирад.)

## Истифодаи library

```rust
use brusso_bru::{parse, Environment};
use brusso_http::{prepare, variables, Client};

async fn run(request: &str, env: &str) -> Result<(), Box<dyn std::error::Error>> {
    let doc = parse(request)?;
    let env = Environment::from(&parse(env)?);
    let prepared = prepare(&doc, &variables(&doc, Some(&env)))?;
    let response = Client::new()?.send(&prepared.request).await?;
    println!("{} {} ms {} B", response.status, response.elapsed_ms(), response.size());
    Ok(())
}
```

## HTTP ва файлҳо: ҳанӯз нест

- Body: `form-urlencoded`, `graphql`, `file`, `sparql` (хато бармегардонад).
  Кор мекунад: `none`, `json`, `text`, `xml`, `multipartForm`.
- Auth: `oauth1`, `oauth2`, `digest`, `ntlm`, `awsv4`, `wsse` (хато бармегардонад).
  Кор мекунад: `basic`, `bearer`, `apikey`. `inherit` бе auth фиристода мешавад
  ва огоҳӣ медиҳад.
- `collection.bru`, `folder.bru` ва `bruno.json` бор карда намешаванд.
- Блоки `settings` (timeout, redirect, encodeUrl) ба назар гирифта намешавад.
- Изоҳҳо (`//`) дар body-и JSON тоза карда намешаванд.
- Қимати secret variable-ҳо дар файл нест; бояд аз берун дода шавад.
- Script, assert ва test-ҳо хонда ва нигоҳ дошта мешаванд, вале иҷро намешаванд.

Барои `multipartForm` бо роҳи нисбӣ `prepare_in(&doc, &vars, Some(папка))`-ро
истифода баред.

## Дар бораи формати `.bru`

Ҳуҷҷати расмии Bruno мегӯяд, ки `.bru` кӯҳна (deprecated) шудааст, дастгирӣ дар
январи 2028 тамом мешавад ва collection-ҳои нав бо YAML (OpenCollection) сохта
мешаванд.
