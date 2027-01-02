<div align="center">

<img src="website/public/logo.svg" width="96" height="96" alt="Brusso">

# Brusso

**Клиенти API барои desktop, ки бо Rust сохта шудааст**

[**Боргирӣ**](#боргирӣ)  ·  [Вебсайт](https://brusso.vercel.app)  ·  [Имкониятҳо](#имкониятҳо)  ·  [Муқоиса бо Bruno](#муқоиса-бо-bruno)  ·  [Сохтан аз code](#сохтан-аз-code)  ·  [Ҳуҷҷат](#ҳуҷҷати-муфассал)

<a href="website/public/screens/request-light.png">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="website/public/screens/request-dark.png">
<img src="website/public/screens/request-light.png" alt="Brusso: request-и GET ва ҷавоби JSON" width="900">
</picture>
</a>

</div>

Клиенти desktop барои API бо Rust, мувофиқ бо файлҳои `.bru` ва YAML
(OpenCollection)-и Bruno. Electron ва Node.js лозим нест: тиреза бо GPUI кашида мешавад, файлҳои шумо ҳамон `.bru` ва YAML мемонанд.

Brusso лоиҳаи мустақил аст ва ба лоиҳаи Bruno вобаста нест.

## Боргирӣ

Пакетҳои Linux (танҳо x86_64: Fedora, Debian 12+, Ubuntu 24.04+) аз репои имзошудаи худи мо меоянд.

**Fedora**

```bash
sudo curl -fsSLo /etc/yum.repos.d/brusso.repo https://azizovm-doder.github.io/brusso/rpm/brusso.repo
sudo dnf install brusso
```

**Debian / Ubuntu**

```bash
sudo curl -fsSLo /etc/apt/sources.list.d/brusso.sources https://azizovm-doder.github.io/brusso/deb/brusso.sources
sudo apt update && sudo apt install brusso
```

Тафсилот: [packaging/linux/README.md](packaging/linux/README.md).

**macOS ва Windows:** CI онҳоро месозад ва месанҷад, вале боргирии нашршуда ҳанӯз нест.

## Имкониятҳо

| | |
|---|---|
| **Request** | HTTP, GraphQL, WebSocket, gRPC, SSE; ҳамаи намудҳои body |
| **Auth** | Basic, Bearer, API key, Digest, NTLM, AWS v4, OAuth 1 ва 2, WSSE, EdgeGrid |
| **Файлҳо** | `.bru` ва OpenCollection YAML, бе import |
| **Тест** | Script, assert, Runner, `brusso run` барои CI |
| **Git** | diff, commit, pull, push, branch ва merge аз дохили барнома |
| **Import / Export** | Postman, OpenAPI, Swagger, Insomnia, WSDL → Postman, OpenAPI |
| **Иловагӣ** | Mock server, ҳуҷҷати HTML, App-ҳо, secret manager, AI assistant |

Secret manager ва AI assistant бо account-ҳои ҳақиқӣ санҷида нашудаанд.

## Муқоиса бо Bruno

Аз 43 қисми рӯйхат **0 қисм 1:1 тасдиқ шудааст**: муқоисаи пиксел бо Bruno-и ҳақиқӣ ҳанӯз оғоз нашудааст. **Код** маънои «аз рӯи коди Bruno сохта шуд»-ро дорад. Фоиз ҳиссаи қисмҳоест, ки ҳастанд (Код + Қисман).

| Соҳа | Код | Қисман | Нест | Ҳаст |
|---|--:|--:|--:|---|
| Чаҳорчӯба (shell) | 6 | 0 | 3 | `█████████████░░░░░░░` 67% |
| Tab-ҳо ва request | 3 | 8 | 0 | `████████████████████` 100% |
| Response | 3 | 5 | 0 | `████████████████████` 100% |
| Экранҳо ва dialog-ҳо | 2 | 11 | 2 | `█████████████████░░░` 87% |
| **Ҳамагӣ** | **14** | **24** | **5** | `██████████████████░░` 88% |

Рӯйхати пурра: [docs/PARITY.md](docs/PARITY.md). Фарқҳои рафтор дар [ҳуҷҷати муфассал](#ҳуҷҷати-муфассал) ҳастанд.

## Суръат ва RAM

RAM ва ҳаҷм баъди ҳамаи қисмҳо (бо Phase 7) чен шуданд; суръати оғоз пеш аз онҳо ва аз нав
чен нашудааст. Release build, Ubuntu 24.04, 4 vCPU, X11-и виртуалӣ (Xvfb),
бе GPU, demo collection.

| Чӣ | Натиҷа |
|---|---|
| Оғоз (аз `exec` то пайдо шудани дарахт), 5 маротиба | 267–296 ms |
| RAM (PSS) баъд аз 30 сония бекорӣ | 150 MB |
| Ҳаҷми binary | 60 MB |

Дар Wayland ва GPU-и ҳақиқӣ чен карда нашудааст.

## Сохтан аз code

Rust 1.94.1 ё навтар лозим аст (SDK-и Anthropic онро талаб мекунад). Ман танҳо бо Rust 1.100 дар Ubuntu 24.04 санҷидам.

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

Барои илова кардан ба менюи барномаҳо (бе `sudo`, дар папкаи хонагии худ):

```bash
./install.sh            # насб ё навсозӣ
./install.sh uninstall  # нест кардан
```

Барои санҷиш environment-и `demo`-ро интихоб кунед (боло, тарафи рост). Он ба
`jsonplaceholder.typicode.com` мефиристад, ки server-и санҷишии оммавӣ аст.

### Санҷиш

UI дар X11 (Xvfb) ва Wayland (weston дар дохили он) санҷида шуд, на дар
GNOME-и ҳақиқӣ ё Fedora. Равзанаҳои интихоби файли система (**Browse…**,
**Save response to file…**, **Save report**) санҷида нашудаанд. Import/export
бо converter-ҳои худи Bruno (`@usebruno/converters` 0.26.0) муқоиса шуд, на бо
Postman. Протоколҳо, proxy, certificate ва Git танҳо бо server ва remote-и
маҳаллӣ санҷида шуданд.

```bash
cargo test --workspace
```

Тестҳо ба интернет намебароянд: server-и санҷишӣ дар `127.0.0.1` кор мекунад.
(Бори аввал cargo crate-ҳоро аз crates.io мегирад.) Digest, NTLM, AWS v4 ва
OAuth 1 бо мисолҳои расмии стандарт санҷида шудаанд, на бо server-и ҳақиқӣ.

## Ҳуҷҷати муфассал

<details>
<summary><b>Чӣ кор мекунад</b></summary>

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

- Sidebar чанд collection-ро дар як вақт нишон медиҳад; folder-ҳо пӯшида
  оғоз мешаванд ва ҳолати кушода нигоҳ дошта мешавад.
- **Open collection**: папкаи collection, workspace (`workspace.yml`) ё папкае,
  ки дар дохилаш collection-ҳо ҳастанд (то 6 сатҳ).
- Бори аввал (ва аз **+** → **Open what Bruno has**) collection ва
  workspace-ҳое, ки Bruno кушодааст, аз `preferences.json`-и он гирифта
  мешаванд. Brusso дар он чизе наменависад.
- Environment-ҳои global-и workspace (`environments/*.yml`) дар менюи
  environment ҳамчун **Global environment** ҳастанд. Қимати secret-ҳоро Bruno
  рамзгузорӣ мекунад, онҳоро дар Brusso як бор аз нав ворид кунед.
- Мисли Bruno танҳо `.git`, `node_modules`, `environments`-и решавӣ ва рӯйхати
  `ignore` пинҳон мешаванд; symlink-ҳо пайгирӣ мешаванд.
- Вақте тиреза боз фаъол мешавад, дарахт аз диск аз нав хонда мешавад.
- Ҳарду формат: `.bru` (`bruno.json`) ва YAML-и OpenCollection
  (`opencollection.yml`). Collection-и нав бо YAML сохта мешавад, мисли Bruno.
- Танзимоти collection ва folder: headers, auth, vars, script, tests; ном ва
  `scripts.flow`; `.env` (`{{process.env.NAME}}`).
- Request, folder ва collection-и нав; rename, duplicate, delete (клики рост
  дар дарахт), ҷустуҷӯ, tab-ҳо.
- Таҳрири environment ва secret variable-ҳо.
- **Runner**: ҳама request-ҳои collection ё folder, бо натиҷаи тестҳо,
  `setNextRequest`, `skipRequest`, `stopExecution`; data file (CSV ё JSON),
  шумораи iteration, ҳисоботи JSON, JUnit ва HTML (**Save report**). Равзанаи
  интихоби файл барои **Save report** ва **Browse…** санҷида нашудааст;
  роҳи data file-ро дастӣ низ навиштан мумкин.

**Import ва export** (менюи `⋮` дар паҳлӯи **Collections**)

- Import: Postman collection (v2.0, v2.1) ва environment, OpenAPI 3 ва
  Swagger 2 (JSON ё YAML). Натиҷа collection-и нави YAML аст. Роҳи файлро
  навиштан ҳам мумкин аст.
- Import: Insomnia (v4 ва v5, бо environment-ҳо) ва WSDL 1.1 (ҳар operation-и
  SOAP бо envelope-и намунавӣ; schema-ҳои файлҳои дигар хонда намешаванд).
  Бо файлҳои намунавӣ санҷида шуданд, на бо export-и Insomnia-и ҳақиқӣ.
- Export: Postman v2.1 ё OpenAPI 3 (YAML, JSON).
- Маҳдудиятҳо: response examples ворид намешаванд; script-ҳои `pm.*` танҳо
  барои даъватҳои маъмул табдил меёбанд (боқимонда номбар мешавад); қимати
  secret-ҳои environment нусха намешавад; OpenAPI дар як роҳ ва метод танҳо як
  request медорад.

**Variable-ҳо**

- `{{name}}` дар URL ва body ранг мегирад (сурх: қимат надорад). Дар body hover
  қиматро нишон медиҳад ва пас аз `{{` номҳо пешниҳод мешаванд.
- Зери URL variable-ҳои бе қимат: клик кунед, то қиматро ба environment
  нависед. Матни интихобшудаи response-ро ҳам ба variable гирифтан мумкин
  (`⋯` → **Save selection as variable…**).
- Global environment (барои ҳама collection-ҳо, дар папкаи танзимоти Brusso),
  `extends` байни environment-ҳо, environment-и охирин нигоҳ дошта мешавад.
- `{{$guid}}`, `{{$randomEmail}}` ва монанди онҳо; `{{?ном}}` пеш аз Send
  қиматро мепурсад.
- **Generate code** (`<>` дар паҳлӯи Send): cURL, JavaScript (fetch, axios),
  Python, Go. Digest, NTLM, AWS v4, OAuth ва файлҳои бинарӣ дар код нестанд.

**Асбобҳо**

- **Ҷустуҷӯ** (`Ctrl+K`): request-ро аз рӯи ном, method, папка ё URL меёбад.
- **History**: 200 request-и охирин. Танҳо URL-и навишташуда (бо `{{variables}}`)
  нигоҳ дошта мешавад, на қиматҳо.
- **Cookies**: дидан, илова ва нест кардан. Cookie-ҳои мӯҳлатдор дар
  `cookies.json` (бе рамзгузорӣ, танҳо барои корбар хонда мешавад) мемонанд.
- **Response examples**: ҷавобро дар файли request нигоҳ медорад, мисли Bruno.
  `set-cookie` навишта намешавад; пеш аз commit худи body-ро санҷед.

Муқоиса бо Bruno қисм ба қисм: [docs/PARITY.md](docs/PARITY.md).

**Ҷойи тугмаҳо** (мисли Bruno): Preferences, Theme, GitHub, Search ва Cookies
дар status bar-и поён; History, Close all ва Save all дар `⋮`-и sidebar;
Runner, Mock server, Proxy, Secret manager ва environment дар сатри collection.
Theme аз аввал **System** аст ва ҳамроҳи light/dark-и компютер зинда иваз мешавад.

**Протоколҳо**

- **SSE** (`text/event-stream`): ҷавоб ҳангоми омадан нишон дода мешавад,
  **Stop** онро қатъ мекунад ва чизи гирифташуда мемонад.
- **WebSocket** (New request → WebSocket): Connect, паёмҳои дар файл
  нигоҳдошта, log-и паёмҳо, tab-и **Auth**. Proxy ва client certificate-и
  collection ва танзимоти TLS мисли HTTP кор мекунанд. Паёми binary танҳо
  гирифта мешавад (Bruno низ онро намефиристад).
- **gRPC** (New request → gRPC): method-ҳо аз файли `.proto` (бе `protoc`)
  ё аз server reflection (v1); unary ва ҳар се намуди stream; metadata;
  тугмаи **Template**. `grpc://` бе TLS, `grpcs://` бо TLS. Tab-и **Auth**, proxy ва
  client certificate кор мекунанд. Server-и санҷишӣ:
  `cargo run -p brusso-http --example grpc_server`.
- **GraphQL schema** (Body → graphql → **Schema**): schema аз server бо
  introspection хонда мешавад; field, argument ва union-ҳоро интихоб мекунед,
  query ва variables сохта мешаванд (**Use this query** матни пештараро иваз
  мекунад). Қимати variables холӣ ё намунавӣ аст, онро худатон пур кунед.
  Баъди хонда шудани schema editor-и query field, argument, қимати enum,
  variable ва type-ро пешниҳод мекунад (ҳангоми навиштан ё **Ctrl+Space**).
  Ҳанӯз нест: ҷустуҷӯ дар schema, санҷиши хатоҳои query дар editor. Бо
  server-и санҷишӣ санҷида шуд, на бо server-и GraphQL-и ҳақиқӣ.

**Барнома**

- Сарлавҳаи худӣ бо тугмаҳои тиреза (GNOME дар Wayland ба барнома чорчӯба
  намедиҳад), sidebar-и **Collections**, tab-ҳо.
- Request ва folder-ро бо муш кашида ба folder-и дигар ё ҷои дигар мегузоред;
  тартиб (`seq`) дар файлҳо нигоҳ дошта мешавад.
- **New request**: HTTP, GraphQL ё аз фармони `curl` (`-X`, `-H`, `-d`,
  `--json`, `-F`, `-u`, `-b`, `-G`, `-I`). Файлҳои `@…` хонда намешаванд.
  Option-ҳои дастгиринашуда (масалан `--proxy`, `--cert`) номбар мешаванд.
- **Response**: Pretty, Raw ё Preview (расм ва HTML-и оддӣ, бе CSS ва
  JavaScript), нусхабардорӣ, нигоҳ доштан ба файл.
- **Prettify** барои body-и JSON; `{{var}}` вайрон намешавад.
- Response дар паҳлӯ ё зери request; sidebar-ро пинҳон кардан мумкин.
- Settings: санҷиши SSL/TLS, cookie, timeout, proxy, CA-и иловагӣ (PEM),
  хомӯш кардани script, таваққуфи Runner.
- Мавзӯи равшан/торик ва collection-ҳои охирин нигоҳ дошта мешаванд.

| Shortcut | Кор |
|---|---|
| `Ctrl+Enter` | фиристодан |
| `Ctrl+S`, `Ctrl+Shift+S` | нигоҳ доштан, ҳамаро |
| `Ctrl+N` | request-и нав |
| `Ctrl+W`, `Ctrl+Shift+W` | бастани tab, ҳамаро |
| `Ctrl+Shift+T` | кушодани tab-и басташуда |
| `Ctrl+1`…`Ctrl+9`, `Ctrl+Shift+[` / `]` | гузаштан байни tab-ҳо |
| `Ctrl+F` | ҷустуҷӯ дар collection |
| `Ctrl+E` | environment-ҳо |
| `Ctrl+J` | response дар паҳлӯ ё поён |
| `Ctrl+\` | sidebar |
| `Alt+Shift+F` | Prettify |
| `Ctrl+,` | Settings |
| `Ctrl+K` | ҷустуҷӯи request дар ҳамаи collection-ҳои кушода |
| `Ctrl +`, `Ctrl -`, `Ctrl 0` | калон, хурд, ҳаҷми оддӣ (80–160%) |

</details>

<details>
<summary><b>Proxy ва client certificate</b></summary>

Менюи сатри collection → **Proxy and certificates…**. Дар
`bruno.json` ё `opencollection.yml` бо ҳамон шакли Bruno нигоҳ дошта мешавад.

- Proxy: танзимоти Brusso, proxy-и худӣ (HTTP, HTTPS ё SOCKS, бо login) ё бе
  proxy.
- Certificate барои domain (`*` мумкин): PEM (`.pem` + `.key`) ё PFX/P12, бо
  passphrase. Танҳо ба HTTPS ва ба ҳамон host нишон дода мешавад (Bruno охири
  номро намесанҷад).
- Барои HTTP, WebSocket ва gRPC. Password ва passphrase
  дар файл кушода меистанд: `{{variable}}` истифода баред.
- Бо server-ҳои маҳаллӣ санҷида шуд, на бо proxy-и ҳақиқии ширкат.

</details>

<details>
<summary><b>Git</b></summary>

Клики рост дар номи collection → **Git…**: файлҳои тағйирёфта ва diff, commit-и
файлҳои интихобшуда, бекор кардани тағйироти файл, **Pull** (бо merge), **Push**, branch, **Merge** (ҳангоми conflict барои ҳар файл
**Mine** ё **Theirs**, ё **Abort merge**). Clone: тугмаи `+` → **Clone
repository…**.

- Барномаи `git`-и худи шуморо истифода мебарад. Password напурсида мешавад:
  барои remote SSH key ё credential helper лозим аст.
- `.env`, `.pem`, `.key`, `.p12` бо ранги сурх ва бе интихоб меоянд.
- Ҳанӯз нест: ҳалли conflict сатр ба сатр.
- Дар repository-и бегона эҳтиёт бошед: commit ва pull hook-ҳои онро иҷро
  мекунанд (мисли `git` дар terminal).
- Бо remote-и маҳаллӣ санҷида шуд, на бо GitHub.

</details>

<details>
<summary><b>Ҳуҷҷати HTML</b></summary>

Клики рост дар номи collection → **Generate docs…**, ё дар terminal:

```bash
brusso docs generate -o api.html --envs local
```

- Як саҳифаи HTML бе JavaScript: папкаҳо, request-ҳо, `docs` (Markdown),
  params, headers, body ва examples.
- Қимати secret variable-ҳо навишта намешавад. Header ва variable-ҳои
  token/password/key, ки дастӣ навишта шудаанд, `********` мешаванд.
  Body ва examples ҳамон тавре ки ҳастанд мераванд: пеш аз паҳн кардан хонед.
- Намуди саҳифа аз Bruno фарқ дорад; дар browser санҷида нашудааст.

</details>

<details>
<summary><b>Mock server</b></summary>

Клики рост дар номи collection → **Mock server…**, ё дар terminal:

```bash
brusso mock . --port 4000 --delay 200
```

- Аз **Response examples**-и request-ҳо ҷавоб медиҳад, ё аз файли OpenAPI /
  Swagger (майдони **OpenAPI file**, ё `brusso mock --openapi api.yaml`).
  Танҳо дар
  `127.0.0.1`. CORS кушода аст (мисли Bruno).
- Мувофиқат аз рӯи method ва path; `:id` ва `{{var}}` ба ҳар қимат мувофиқанд.
- Агар чанд example бошад: аввал аз рӯи query, баъд ҷавоби муваффақ. Бо header-и
  `x-mock-response-name` ё `x-mock-response-code` якеро интихоб кунед (ин
  header-ҳо хоси Brusso мебошанд).
- Log-и 500 request-и охирин; `404` рӯйхати route-ҳоро нишон медиҳад.
- Ҳанӯз нест: rule-ҳо аз рӯи body/header, mock-и дастӣ (бе example).

</details>

<details>
<summary><b>App-ҳо</b></summary>

Саҳифаи HTML-и худатон болои як request ё болои тамоми collection, бо
`window.bru.ctx`-и Bruno (`submitRequest`, `runRequest`, `listRequests`,
variables, tests).

- App-и collection: клики рост → **New app**. App-и request: клики рост дар
  request → **App…**. Дар файл бо ҳамон шакли Bruno нигоҳ дошта мешавад.
- Фарқ: Bruno онро дар дохили барнома нишон медиҳад, Brusso **дар browser**
  (**Open in browser**). Server танҳо дар `127.0.0.1` аст ва калиди тасодуфӣ
  дорад.
- `bru.ctx.variables.resolved` secret-ҳоро намедиҳад (Bruno-ро насанҷидаам).
- **App-и collection-и бегона метавонад request-ҳоро бо secret-ҳои шумо
  фиристад ва ҷавобро ба берун барад.** Танҳо коди боэътимодро кушоед.
- Бо DOM-и санҷишӣ (`jsdom`) санҷида шуд, дар browser-и ҳақиқӣ ва бо React не.

</details>

<details>
<summary><b>Secret manager</b></summary>

HashiCorp Vault, AWS Secrets Manager, Azure Key Vault, Google Cloud Secret
Manager, 1Password. Environment-ро интихоб
кунед → менюи сатри collection → **Secret manager…**.

- Дар environment танҳо номҳо навишта мешаванд (`externalSecrets`-и Bruno).
  Қиматҳо танҳо дар хотира мемонанд: `{{ном.калид}}`.
- Калидҳо дар файли алоҳида (`KEY=value`), берун аз collection. Brusso танҳо
  роҳи онро нигоҳ медорад. Дар terminal: `brusso run --env prod
  --secrets-env-file ~/prod-secrets.env`.
  - Vault: `BRUNO_HASHICORP_VAULT_SERVER_URL`, `…_TOKEN`; ё
    `…_APPROLE_ROLE_ID` ва `…_APPROLE_SECRET_ID`; ё LDAP.
  - AWS: `BRUNO_AWS_ACCESS_KEY_ID`, `BRUNO_AWS_SECRET_ACCESS_KEY`,
    `BRUNO_AWS_REGION` (ё `AWS_PROFILE`).
  - Azure: `BRUNO_AZURE_TENANT_ID`, `…_CLIENT_ID`, `…_CLIENT_SECRET`; ё
    `BRUNO_AZURE_AUTH_METHOD=cli` (`az login`).
  - Google Cloud: `BRUNO_GCP_SECRETS_MANAGER_CLIENT_EMAIL`,
    `…_PRIVATE_KEY` (аз service account key). Қимати сатр project ID аст,
    ҳамаи secret-ҳои он гирифта мешаванд: `{{ном.secret-id}}`.
  - 1Password: `BRUNO_ONE_PASSWORD_SERVICE_ACCOUNT_TOKEN`. Қимати сатр
    `op://vault/item/field` аст: `{{ном}}`. Барои ин 1Password CLI (`op`)
    бояд насб бошад.
- Ҳисоботҳои `brusso run` ин қиматҳоро мепӯшонанд.
- **Эҳтиёт:** агар барои collection файли калидҳо интихоб шуда бошад, ҳар
  secret-е, ки environment-и он ном мебарад (масалан баъди `git pull`),
  гирифта мешавад ва script-ҳо онро дида метавонанд.
- **Бо account-ҳои ҳақиқӣ санҷида нашудааст**, танҳо бо server-ҳои қалбакии
  маҳаллӣ.
- Vault Cloud (HCP Vault Secrets) нест: HashiCorp худи ин хизматро бастааст
  (1 июли 2026). HCP Vault Dedicated ҳамчун Vault-и муқаррарӣ кор мекунад.

</details>

<details>
<summary><b>AI assistant</b></summary>

Дар tab-ҳои **Script**, **Tests** ё **Docs** → **Write with AI…**. Натиҷаро
аввал мебинед, баъд **Replace** ё **Add below**; файл танҳо бо `Ctrl+S`
нигоҳ дошта мешавад.

- Provider: Anthropic (SDK-и расмӣ), OpenAI ё ҳар server-и OpenAI-compatible
  (масалан Ollama).
- Калиди худи шумо: дар равзана (дар `~/.config/brusso/ai.json` **бе
  рамзгузорӣ**, permission 0600), ё `ANTHROPIC_API_KEY` / `OPENAI_API_KEY`.
  Барои Anthropic sign-in-и `ant auth login` низ кор мекунад
  (`ant` CLI: https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart).
- Фиристода мешавад: method, URL, номи header-ҳо, body, матни ҳозира ва (агар
  ишора кунед) response-и охирин. Қимати header ва query, auth ва secret
  variable-ҳо фиристода намешаванд. Агар token-ро дастӣ дар body ё URL path
  навишта бошед, он меравад.
- **Бо AI-и ҳақиқӣ санҷида нашудааст**, танҳо бо server-и қалбакӣ.
- **Autocomplete** (мисли Bruno): дар Settings-и ҳамин равзана
  **Suggest while typing…**-ро фаъол кунед (аввал хомӯш аст). Ҳангоми таваққуф
  дар editor-и script ё tests матни хира пайдо мешавад, **Tab** қабул мекунад.
  Модели пешфарз барои Anthropic `claude-haiku-5-5` аст. Ҳар дархост ба
  ҳисоби калиди шумост. Хатоҳо намоиш дода намешаванд: калидро бо
  **Generate** санҷед.

</details>

<details>
<summary><b><code>brusso run</code> (terminal ва CI)</b></summary>

```bash
cd my-collection
brusso run --env local --csv-file-path users.csv --reporter-junit report.xml
brusso run users -r --bail --reporter-html report.html
```

- Option-ҳо мисли `bru run`: `--env`, `--env-var`, `--global-env`, `-r`,
  `--csv-file-path`, `--json-file-path`, `--iteration-count`, `--delay`,
  `--bail`, `--tags`, `--exclude-tags`, `--tests-only`, `--insecure`, `--cacert`,
  `--disable-cookies`, `--noproxy`, `--env-file`, `--client-cert-config`,
  `-o`/`-f`, `--reporter-json/junit/html`,
  `--reporter-skip-…`. Ҳама: `brusso run --help`.
- Exit code: `0` ҳама гузашт, `1` request, assertion ё test афтод.
- Дар script: `bru.runner.iterationData.get/has/unset`, `iterationIndex`,
  `totalIterations`. Қимати data file аз дигар variable-ҳо боло аст.
- Ҳисобот secret variable-ҳо, қиматҳои `.env` ва header-ҳои
  `Authorization`/`Cookie`-ро бо `********` мепӯшонад (Bruno header-ҳоро
  намепӯшонад). Body-и response метавонад token дошта бошад: пеш аз паҳн
  кардан санҷед ё `--reporter-skip-body` диҳед.
- Secret-ҳое, ки дар барнома нигоҳ дошта шудаанд, истифода мешаванд; дар CI
  онҳоро бо `--env-var name=value` диҳед.
- Дар CI бе вобастагиҳои графикӣ: `cargo build --release -p brusso-run`
  (`target/release/brusso-cli run …`).
- Формати ҳисоботҳо ба Bruno наздик аст, вале айнан як нест.

</details>

<details>
<summary><b>Script, Assert, Tests</b></summary>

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

</details>

<details>
<summary><b>Form-data (<code>multipartForm</code>)</b></summary>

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

</details>

<details>
<summary><b>Формати YAML (OpenCollection)</b></summary>

- Бо файлҳое санҷида шудааст, ки китобхонаи худи Bruno
  (`@usebruno/filestore` 0.15.0) навиштааст, ва файлҳои Brusso бо ҳамон
  китобхона хонда мешаванд. Бо худи барномаи Bruno санҷида нашудааст.
- Ҳангоми save танҳо қисми тағйирёфта аз нав навишта мешавад. `examples`,
  `description` ва калидҳои номаълум мемонанд.
- **Comment-ҳои `#` дар файли тағйирёфта гум мешаванд.**
- Табдил додани collection-и `.bru` ба YAML дар Brusso ҳанӯз нест.

</details>

<details>
<summary><b>Нигоҳ доштан чӣ гуна кор мекунад</b></summary>

- Дар `.bru` блокҳое, ки тағйир надодаед (аз ҷумла номаълумҳо), байт ба байт
  мемонанд.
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

</details>

<details>
<summary><b>Фарқ аз Bruno</b></summary>

- Redirect ба host-и дигар header-и `Authorization`-ро намебарад, агар
  `forwardAuthorizationHeader: true` набошад (Bruno онро пешфарз мебарад).
- `{{process.env.X}}` танҳо аз `.env`-и collection гирифта мешавад, на аз
  муҳити система.
- OAuth 2 authorization code/implicit: саҳифаи воридшавӣ дар browser-и система
  кушода мешавад, ва callback URL бояд `http://localhost:PORT/...` бошад.
- Secret variable-ҳо дар `~/.config/brusso/secrets.json` **бе рамзгузорӣ**
  (permission 0600) нигоҳ дошта мешаванд.
- Drag-and-drop дар sidebar танҳо дар дохили як collection кор мекунад.
- Ранг, андоза, padding ва margin аз коди Bruno гирифта шудаанд, icon-ҳо
  Tabler (ҳамон маҷмӯае, ки Bruno дорад): `THIRD_PARTY_NOTICES.md`. Лекин UI
  бо GPUI сохта шудааст, на бо HTML, ва паҳлӯи Bruno-и кушода муқоиса
  нашудааст, аз ин рӯ фарқҳои хурд мумкинанд.
- Ҳарфи Bruno (Inter) дар дохили барнома аст, насб кардани он лозим нест.

</details>

<details>
<summary><b>Ҳанӯз нест</b></summary>

- Rule-ҳои mock; App дар дохили барнома.
- Ҳангоми `kill` ё баромадан аз система пурсиши тағйироти нигоҳнадошта
  намебарояд.

</details>

<details>
<summary><b>Дар бораи формати <code>.bru</code></b></summary>

Ҳуҷҷати расмии Bruno мегӯяд, ки `.bru` кӯҳна (deprecated) шудааст, дастгирӣ дар
январи 2028 тамом мешавад ва collection-ҳои нав бо YAML (OpenCollection) сохта
мешаванд. Brusso ҳардуро мехонад ва менависад.

</details>

## Crate-ҳо

| Crate | Чӣ мекунад |
|---|---|
| `crates/brusso-bru` | Parser ва serializer-и `.bru`, навсозии файл бе талаф |
| `crates/brusso-http` | `{{var}}`, body, auth, redirect, cookie, фиристодан (`reqwest`/`tokio`) |
| `crates/brusso-script` | Script, test, assert ва vars дар QuickJS (`rquickjs`) |
| `crates/brusso-run` | Collection, мерос аз collection/folder, иҷрои request, Runner, танзимот |
| `crates/brusso-ui` | Барномаи desktop бо `gpui =0.3.0` ва `gpui-component =1.2.0` |

## Китобхонаҳои сеюм

`crates/brusso-script/vendor/` нусхаи chai 4.5.0, lodash 4.17.21, crypto-js
4.2.0 ва moment 2.30.1-ро дорад (ҳама MIT, матни license дар ҳамон папка).

Дигар қисмҳои бегона (Bruno, Inter, Tabler Icons): [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
