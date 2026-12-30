# Brusso

Клиенти desktop барои API бо Rust, мувофиқ бо файлҳои `.bru`-и Bruno.

## Crate-ҳо

| Crate | Чӣ мекунад |
|---|---|
| `crates/brusso-bru` | Parser ва serializer-и `.bru`, навсозии файл бе талаф |
| `crates/brusso-http` | `{{var}}`, body, auth, redirect, cookie, фиристодан (`reqwest`/`tokio`) |
| `crates/brusso-script` | Script, test, assert ва vars дар QuickJS (`rquickjs`) |
| `crates/brusso-run` | Collection, мерос аз collection/folder, иҷрои request, Runner, танзимот |
| `crates/brusso-ui` | Барномаи desktop бо `gpui =0.3.0` ва `gpui-component =1.2.0` |

## Насб ва оғоз (Linux)

Rust 1.87 ё навтар лозим аст. Ман танҳо бо Rust 1.100 дар Ubuntu 24.04 санҷидам.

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

Барои санҷиш environment-и `demo`-ро интихоб кунед (боло, тарафи рост). Он ба
`jsonplaceholder.typicode.com` мефиристад, ки server-и санҷишии оммавӣ аст.

## Чӣ кор мекунад

**Request**

- Методҳо, URL, Params (query ва path), Headers.
- Body: `json`, `text`, `xml`, `sparql`, `graphql`, `formUrlEncoded`,
  `multipartForm`, `file`.
- Auth: `basic`, `bearer`, `apikey`, `digest`, `ntlm`, `awsv4`, `oauth1`,
  `oauth2` (client credentials, password, authorization code бо PKCE,
  implicit; refresh), `wsse`, `akamai-edgegrid`, `inherit`.
- Vars, Script, Assert, Tests, Docs ва Settings-и request (encodeUrl,
  redirect, timeout).

**Collection**

- `collection.bru` ва `folder.bru`: headers, auth, vars, script, tests;
  `bruno.json` (`name`, `scripts.flow`), `.env` (`{{process.env.NAME}}`).
- Request, folder ва collection-и нав; rename, duplicate, delete (клики рост
  дар дарахт), ҷустуҷӯ, tab-ҳо.
- Таҳрири environment ва secret variable-ҳо.
- **Runner**: ҳама request-ҳои collection ё folder, бо натиҷаи тестҳо,
  `setNextRequest`, `skipRequest`, `stopExecution`.

**Барнома**

- Settings: санҷиши SSL/TLS, cookie, timeout, proxy, хомӯш кардани script,
  таваққуфи Runner.
- Мавзӯи равшан/торик ва collection-ҳои охирин нигоҳ дошта мешаванд.
- Shortcut: `Ctrl+Enter` фиристодан, `Ctrl+S` нигоҳ доштан, `Ctrl+N` request-и
  нав, `Ctrl+W` бастани tab.

## Script, Assert, Tests

- Объектҳо: `bru`, `req`, `res`, `test`, `expect`, `assert` (chai), `console`.
- `bru.sendRequest`, `bru.runRequest`, `bru.sleep`, `bru.setVar/setEnvVar/…`.
- `require`: `chai`, `lodash`, `crypto-js`, `moment`, `uuid`, `nanoid`, `axios`
  (shim-и оддӣ) ва файлҳои `.js`/`.json`-и дохили collection.
- Script дар sandbox аст: ба файлҳои берун аз collection роҳ надорад. Аммо он
  метавонад request фиристад, аз ин рӯ **script-и collection-и бегона
  variable ва secret-ҳои шуморо ба берун фиристода метавонад**. Пеш аз Send онро
  хонед ё дар Settings script-ро хомӯш кунед.
- `bru.setEnvVar` танҳо то бастани барнома мемонад, ба файл навишта намешавад.
- Нест: package-ҳои дигари npm, `jsonSchema`, `bru.visualize`, `res.jq`,
  `bru.cookies.jar()`, `req.onFail`.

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

## Фарқ аз Bruno

- Redirect ба host-и дигар header-и `Authorization`-ро намебарад, агар
  `forwardAuthorizationHeader: true` набошад (Bruno онро пешфарз мебарад).
- `{{process.env.X}}` танҳо аз `.env`-и collection гирифта мешавад, на аз
  муҳити система.
- OAuth 2 authorization code/implicit: саҳифаи воридшавӣ дар browser-и система
  кушода мешавад, ва callback URL бояд `http://localhost:PORT/...` бошад.
- Secret variable-ҳо дар `~/.config/brusso/secrets.json` **бе рамзгузорӣ**
  (permission 0600) нигоҳ дошта мешаванд.
- Намуди UI ба Bruno танҳо наздик аст: ранг ва тарҳ аз код ё файлҳои Bruno
  гирифта нашудаанд.

## Ҳанӯз нест

- gRPC, WebSocket; формати нави YAML (OpenCollection).
- Import/export (Postman, OpenAPI), Git дар UI, code generator, response
  examples, global environment.
- Client certificate ва proxy-и алоҳидаи collection аз `bruno.json`.
- Runner: iteration бо CSV/JSON ва ҳисобот; CLI.
- Ҳангоми `kill` ё баромадан аз система пурсиши тағйироти нигоҳнадошта
  намебарояд.

## Суръат ва RAM

Release build, Ubuntu 24.04, 4 vCPU, X11-и виртуалӣ (Xvfb 1280x800), бе GPU
(software Vulkan), demo collection.

| Чӣ | Натиҷа |
|---|---|
| Оғоз (аз `exec` то пайдо шудани дарахт), 5 маротиба | 267–296 ms |
| RAM (PSS) баъд аз 30 сония бекорӣ | 157 MB |
| Ҳаҷми binary | 52 MB |

Дар Wayland ва GPU-и ҳақиқӣ чен карда нашудааст.

## Санҷиш

```bash
cargo test --workspace
```

Тестҳо ба интернет намебароянд: server-и санҷишӣ дар `127.0.0.1` кор мекунад.
(Бори аввал cargo crate-ҳоро аз crates.io мегирад.) Digest, NTLM, AWS v4 ва
OAuth 1 бо мисолҳои расмии стандарт санҷида шудаанд, на бо server-и ҳақиқӣ.

## Китобхонаҳои JavaScript

`crates/brusso-script/vendor/` нусхаи chai 4.5.0, lodash 4.17.21, crypto-js
4.2.0 ва moment 2.30.1-ро дорад (ҳама MIT, матни license дар ҳамон папка).

## Дар бораи формати `.bru`

Ҳуҷҷати расмии Bruno мегӯяд, ки `.bru` кӯҳна (deprecated) шудааст, дастгирӣ дар
январи 2028 тамом мешавад ва collection-ҳои нав бо YAML (OpenCollection) сохта
мешаванд.
