<div align="center">

<img src="website/public/logo.svg" width="96" height="96" alt="Brusso">

# Brusso

**A desktop API client built with Rust**

[**Download**](#download)  ·  [Website](https://brusso.vercel.app)  ·  [Features](#features)  ·  [Comparison with Bruno](#comparison-with-bruno)  ·  [Build from source](#build-from-source)  ·  [Documentation](#detailed-documentation)

<a href="website/public/screens/request-light.png">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="website/public/screens/request-dark.png">
<img src="website/public/screens/request-light.png" alt="Brusso: a GET request and its JSON response" width="900">
</picture>
</a>

</div>

A desktop API client in Rust, compatible with Bruno's `.bru` and YAML
(OpenCollection) files. No Electron or Node.js needed: the window is drawn with GPUI, and your files stay the same `.bru` and YAML.

Brusso is an independent project and is not affiliated with the Bruno project.

## Download

The Linux packages (x86_64 only: Fedora, Debian 12+, Ubuntu 24.04+) come from our own signed repository.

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

Details: [packaging/linux/README.md](packaging/linux/README.md).

**macOS and Windows:** CI builds and tests them, but there is no published download yet.

## Features

| | |
|---|---|
| **Request** | HTTP, GraphQL, WebSocket, gRPC, SSE; all body types |
| **Auth** | Basic, Bearer, API key, Digest, NTLM, AWS v4, OAuth 1 and 2, WSSE, EdgeGrid |
| **Files** | `.bru` and OpenCollection YAML, no import needed |
| **Testing** | Script, assert, Runner, `brusso run` for CI |
| **Git** | diff, commit, pull, push, branch and merge from inside the app |
| **Import / Export** | Postman, OpenAPI, Swagger, Insomnia, WSDL → Postman, OpenAPI |
| **Extras** | Mock server, HTML docs, Apps, secret manager, AI assistant |

The secret manager and AI assistant have not been tested with real accounts.

## Comparison with Bruno

Of the 43 parts on the list, **0 parts are confirmed 1:1**: the pixel comparison with the real Bruno has not started yet. **Code** means "built from Bruno's code". The percentage is the share of parts that exist (Code + Partial).

| Area | Code | Partial | Missing | Present |
|---|--:|--:|--:|---|
| Frame (shell) | 6 | 0 | 3 | `█████████████░░░░░░░` 67% |
| Tabs and request | 3 | 8 | 0 | `████████████████████` 100% |
| Response | 3 | 5 | 0 | `████████████████████` 100% |
| Screens and dialogs | 2 | 11 | 2 | `█████████████████░░░` 87% |
| **Total** | **14** | **24** | **5** | `██████████████████░░` 88% |

Full list: [docs/PARITY.md](docs/PARITY.md). Differences in behavior are in the [detailed documentation](#detailed-documentation).

## Speed and RAM

RAM and size were measured after all the parts (including Phase 7); startup speed was measured before them and has not been
measured again. Release build, Ubuntu 24.04, 4 vCPU, virtual X11 (Xvfb),
no GPU, demo collection.

| What | Result |
|---|---|
| Startup (from `exec` until the tree appears), 5 runs | 267–296 ms |
| RAM (PSS) after 30 seconds idle | 150 MB |
| Binary size | 60 MB |

Not measured on Wayland or a real GPU.

## Build from source

Rust 1.94.1 or newer is required (the Anthropic SDK needs it). Tested only with Rust 1.100 on Ubuntu 24.04.

Ubuntu / Debian:

```bash
sudo apt install build-essential pkg-config cmake libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
  libfontconfig-dev libfreetype-dev libvulkan1 mesa-vulkan-drivers
```

Fedora (package names not tested):

```bash
sudo dnf install gcc gcc-c++ pkgconf-pkg-config cmake libxkbcommon-devel \
  libxkbcommon-x11-devel wayland-devel libxcb-devel libX11-devel \
  fontconfig-devel freetype-devel vulkan-loader mesa-vulkan-drivers
```

Build and open:

```bash
cargo build --release -p brusso-ui
./target/release/brusso examples/demo-collection
```

The first build took about 8 minutes on 4 cores. If you run out of RAM,
add `-j 2`.

To add it to the applications menu (without `sudo`, in your own home folder):

```bash
./install.sh            # install or update
./install.sh uninstall  # remove
```

To try it out, select the `demo` environment (top right). It sends to
`jsonplaceholder.typicode.com`, which is a public test server.

### Testing

The UI was tested on X11 (Xvfb) and Wayland (weston running inside it), not on
real GNOME or Fedora. The system file picker windows (**Browse…**,
**Save response to file…**, **Save report**) have not been tested. Import/export
was compared with Bruno's own converters (`@usebruno/converters` 0.26.0), not with
Postman. Protocols, proxy, certificates and Git were tested only with local
servers and remotes.

```bash
cargo test --workspace
```

The tests do not reach the internet: the test server runs on `127.0.0.1`.
(The first time, cargo downloads crates from crates.io.) Digest, NTLM, AWS v4 and
OAuth 1 were tested with the official examples from the standards, not with a real server.

## Detailed documentation

<details>
<summary><b>What works</b></summary>

**Request**

- Methods, URL, Params (query and path), Headers.
- Body: `json`, `text`, `xml`, `sparql`, `graphql`, `formUrlEncoded`,
  `multipartForm`, `file`.
- Auth: `basic`, `bearer`, `apikey`, `digest`, `ntlm`, `awsv4`, `oauth1`,
  `oauth2` (client credentials, password, authorization code with PKCE,
  implicit; refresh), `wsse`, `akamai-edgegrid`, `inherit`.
- Request Vars, Script, Assert, Tests, Docs and Settings (encodeUrl,
  redirect, timeout).

**Collection**

- The sidebar shows several collections at once; folders start
  closed, and their open state is remembered.
- **Open collection**: a collection folder, a workspace (`workspace.yml`), or a folder
  that has collections inside it (up to 6 levels).
- On first launch (and from **+** → **Open what Bruno has**), the collections and
  workspaces that Bruno has opened are taken from its `preferences.json`.
  Brusso writes nothing to it.
- The workspace's global environments (`environments/*.yml`) are in the
  environment menu as **Global environment**. Bruno encrypts secret
  values, so enter them once again in Brusso.
- As in Bruno, only `.git`, `node_modules`, the root `environments` and the
  `ignore` list are hidden; symlinks are followed.
- When the window becomes active again, the tree is reread from disk.
- Both formats: `.bru` (`bruno.json`) and OpenCollection YAML
  (`opencollection.yml`). A new collection is created with YAML, as in Bruno.
- Collection and folder settings: headers, auth, vars, script, tests; name and
  `scripts.flow`; `.env` (`{{process.env.NAME}}`).
- New request, folder and collection; rename, duplicate, delete (right-click
  in the tree), search, tabs.
- Editing environments and secret variables.
- **Runner**: all requests in a collection or folder, with test results,
  `setNextRequest`, `skipRequest`, `stopExecution`; data file (CSV or JSON),
  iteration count, JSON, JUnit and HTML reports (**Save report**). The
  file picker window for **Save report** and **Browse…** has not been tested;
  you can also type the data file path by hand.

**Import and export** (the `⋮` menu next to **Collections**)

- Import: Postman collection (v2.0, v2.1) and environment, OpenAPI 3 and
  Swagger 2 (JSON or YAML). The result is a new YAML collection. You can also
  type the file path.
- Import: Insomnia (v4 and v5, with environments) and WSDL 1.1 (each SOAP
  operation with a sample envelope; schemas in other files are not read).
  Tested with sample files, not with a real Insomnia export.
- Export: Postman v2.1 or OpenAPI 3 (YAML, JSON).
- Limitations: response examples are not imported; `pm.*` scripts are converted
  only for common calls (the rest are listed); secret values
  in environments are not copied; OpenAPI keeps only one request per
  path and method.

**Variables**

- `{{name}}` is colored in the URL and body (red: no value). In the body, hovering
  shows the value, and names are suggested after `{{`.
- Variables without a value are listed under the URL: click one to write its value to the
  environment. You can also save selected response text to a variable
  (`⋯` → **Save selection as variable…**).
- Global environment (for all collections, in Brusso's settings folder),
  `extends` between environments, and the last environment is remembered.
- `{{$guid}}`, `{{$randomEmail}}` and similar; `{{?name}}` asks for the value
  before Send.
- **Generate code** (`<>` next to Send): cURL, JavaScript (fetch, axios),
  Python, Go. Digest, NTLM, AWS v4, OAuth and binary files are not included in the code.

**Tools**

- **Search** (`Ctrl+K`): finds a request by name, method, folder or URL.
- **History**: the last 200 requests. Only the URL as written (with `{{variables}}`)
  is stored, not the values.
- **Cookies**: view, add and delete. Cookies with an expiry date stay in
  `cookies.json` (unencrypted, readable only by the user).
- **Response examples**: saves the response in the request file, as in Bruno.
  `set-cookie` is not written; check the body itself before you commit.

Part-by-part comparison with Bruno: [docs/PARITY.md](docs/PARITY.md).

**Where the buttons are** (as in Bruno): Preferences, Theme, GitHub, Search and Cookies
are in the status bar at the bottom; History, Close all and Save all are in the sidebar's `⋮`;
Runner, Mock server, Proxy, Secret manager and environment are in the collection row.
Theme is **System** by default and changes live with the computer's light/dark setting.

**Protocols**

- **SSE** (`text/event-stream`): the response is shown as it arrives;
  **Stop** ends it and what was received stays.
- **WebSocket** (New request → WebSocket): Connect, messages saved in the
  file, a message log, an **Auth** tab. The collection's proxy and client certificate
  and the TLS settings work as they do for HTTP. Binary messages can only be
  received (Bruno does not send them either).
- **gRPC** (New request → gRPC): methods from a `.proto` file (without `protoc`)
  or from server reflection (v1); unary and all three kinds of stream; metadata;
  a **Template** button. `grpc://` without TLS, `grpcs://` with TLS. The **Auth** tab, proxy and
  client certificate work. Test server:
  `cargo run -p brusso-http --example grpc_server`.
- **GraphQL schema** (Body → graphql → **Schema**): the schema is read from the server by
  introspection; you choose fields, arguments and unions, and the
  query and variables are built (**Use this query** replaces the previous
  text). The variable values are empty or samples; fill them in yourself.
  Once the schema is loaded, the query editor suggests fields, arguments, enum values,
  variables and types (while typing or with **Ctrl+Space**).
  Not available yet: searching the schema, checking the query for errors in the editor.
  Tested with a test server, not with a real GraphQL server.

**App**

- Its own title bar with window buttons (GNOME on Wayland does not give the app a
  frame), a **Collections** sidebar, tabs.
- Drag a request or folder with the mouse to another folder or another position;
  the order (`seq`) is saved in the files.
- **New request**: HTTP, GraphQL or from a `curl` command (`-X`, `-H`, `-d`,
  `--json`, `-F`, `-u`, `-b`, `-G`, `-I`). `@…` files are not read.
  Unsupported options (for example `--proxy`, `--cert`) are listed.
- **Response**: Pretty, Raw or Preview (images and simple HTML, without CSS or
  JavaScript), copy, save to file.
- **Prettify** for JSON bodies; `{{var}}` is not broken.
- Response beside or below the request; the sidebar can be hidden.
- Settings: SSL/TLS verification, cookies, timeout, proxy, extra CA (PEM),
  turning scripts off, Runner delay.
- The light/dark theme and recent collections are remembered.

| Shortcut | Action |
|---|---|
| `Ctrl+Enter` | send |
| `Ctrl+S`, `Ctrl+Shift+S` | save, save all |
| `Ctrl+N` | new request |
| `Ctrl+W`, `Ctrl+Shift+W` | close tab, close all |
| `Ctrl+Shift+T` | reopen closed tab |
| `Ctrl+1`…`Ctrl+9`, `Ctrl+Shift+[` / `]` | switch between tabs |
| `Ctrl+F` | search in the collection |
| `Ctrl+E` | environments |
| `Ctrl+J` | response beside or below |
| `Ctrl+\` | sidebar |
| `Alt+Shift+F` | Prettify |
| `Ctrl+,` | Settings |
| `Ctrl+K` | search for a request in all open collections |
| `Ctrl +`, `Ctrl -`, `Ctrl 0` | larger, smaller, normal size (80–160%) |

</details>

<details>
<summary><b>Proxy and client certificates</b></summary>

Collection row menu → **Proxy and certificates…**. Saved in
`bruno.json` or `opencollection.yml` in the same form Bruno uses.

- Proxy: Brusso's settings, a custom proxy (HTTP, HTTPS or SOCKS, with login) or no
  proxy.
- Certificate for a domain (`*` allowed): PEM (`.pem` + `.key`) or PFX/P12, with a
  passphrase. It is presented only over HTTPS and only to that same host (Bruno does not check
  the end of the name).
- For HTTP, WebSocket and gRPC. The password and passphrase
  are stored in the file as plain text: use `{{variable}}`.
- Tested with local servers, not with a real company proxy.

</details>

<details>
<summary><b>Git</b></summary>

Right-click the collection name → **Git…**: changed files and diff, commit of
selected files, discarding a file's changes, **Pull** (with merge), **Push**, branches, **Merge** (on a conflict, for each file
**Mine** or **Theirs**, or **Abort merge**). Clone: the `+` button → **Clone
repository…**.

- It uses your own `git` program. It does not ask for a password:
  the remote needs an SSH key or a credential helper.
- `.env`, `.pem`, `.key`, `.p12` appear in red and unselected.
- Not available yet: resolving conflicts line by line.
- Be careful in someone else's repository: commit and pull run its
  hooks (like `git` in a terminal).
- Tested with a local remote, not with GitHub.

</details>

<details>
<summary><b>HTML docs</b></summary>

Right-click the collection name → **Generate docs…**, or in a terminal:

```bash
brusso docs generate -o api.html --envs local
```

- A single HTML page without JavaScript: folders, requests, `docs` (Markdown),
  params, headers, body and examples.
- Secret variable values are not written. Headers and variables holding a
  token/password/key that were typed by hand become `********`.
  Body and examples go in as they are: read them before sharing.
- The page looks different from Bruno's; it has not been tested in a browser.

</details>

<details>
<summary><b>Mock server</b></summary>

Right-click the collection name → **Mock server…**, or in a terminal:

```bash
brusso mock . --port 4000 --delay 200
```

- It answers from the requests' **Response examples**, or from an OpenAPI /
  Swagger file (the **OpenAPI file** field, or `brusso mock --openapi api.yaml`).
  Only on
  `127.0.0.1`. CORS is open (as in Bruno).
- Matching is by method and path; `:id` and `{{var}}` match any value.
- If there are several examples: first by query, then a successful response. Choose one with the
  `x-mock-response-name` or `x-mock-response-code` header (these
  headers are specific to Brusso).
- A log of the last 500 requests; `404` shows the list of routes.
- Not available yet: rules by body/header, manual mocks (without an example).

</details>

<details>
<summary><b>Apps</b></summary>

Your own HTML page on top of one request or a whole collection, with
Bruno's `window.bru.ctx` (`submitRequest`, `runRequest`, `listRequests`,
variables, tests).

- Collection app: right-click → **New app**. Request app: right-click the
  request → **App…**. Saved in the file in the same form Bruno uses.
- Difference: Bruno shows it inside the app, Brusso **in the browser**
  (**Open in browser**). The server is only on `127.0.0.1` and has a random
  key.
- `bru.ctx.variables.resolved` does not give out secrets (not checked in Bruno).
- **An app in someone else's collection can send requests with your
  secrets and pass the response outside.** Open only code you trust.
- Tested with a test DOM (`jsdom`), not in a real browser or with React.

</details>

<details>
<summary><b>Secret manager</b></summary>

HashiCorp Vault, AWS Secrets Manager, Azure Key Vault, Google Cloud Secret
Manager, 1Password. Select an environment
→ collection row menu → **Secret manager…**.

- Only names are written in the environment (Bruno's `externalSecrets`).
  Values stay only in memory: `{{name.key}}`.
- The keys go in a separate file (`KEY=value`), outside the collection. Brusso stores
  only its path. In a terminal: `brusso run --env prod
  --secrets-env-file ~/prod-secrets.env`.
  - Vault: `BRUNO_HASHICORP_VAULT_SERVER_URL`, `…_TOKEN`; or
    `…_APPROLE_ROLE_ID` and `…_APPROLE_SECRET_ID`; or LDAP.
  - AWS: `BRUNO_AWS_ACCESS_KEY_ID`, `BRUNO_AWS_SECRET_ACCESS_KEY`,
    `BRUNO_AWS_REGION` (or `AWS_PROFILE`).
  - Azure: `BRUNO_AZURE_TENANT_ID`, `…_CLIENT_ID`, `…_CLIENT_SECRET`; or
    `BRUNO_AZURE_AUTH_METHOD=cli` (`az login`).
  - Google Cloud: `BRUNO_GCP_SECRETS_MANAGER_CLIENT_EMAIL`,
    `…_PRIVATE_KEY` (from the service account key). The row's value is the project ID,
    and all of its secrets are fetched: `{{name.secret-id}}`.
  - 1Password: `BRUNO_ONE_PASSWORD_SERVICE_ACCOUNT_TOKEN`. The row's value
    is `op://vault/item/field`: `{{name}}`. This needs the 1Password CLI (`op`)
    to be installed.
- `brusso run` reports mask these values.
- **Caution:** if a keys file is selected for a collection, every
  secret that its environment names (for example after a `git pull`)
  is fetched, and scripts can see it.
- **Not tested with real accounts**, only with fake local
  servers.
- Vault Cloud (HCP Vault Secrets) is not included: HashiCorp itself has shut this service down
  (1 July 2026). HCP Vault Dedicated works as a regular Vault.

</details>

<details>
<summary><b>AI assistant</b></summary>

In the **Script**, **Tests** or **Docs** tabs → **Write with AI…**. You see the result
first, then choose **Replace** or **Add below**; the file is saved only with
`Ctrl+S`.

- Provider: Anthropic (official SDK), OpenAI or any OpenAI-compatible server
  (for example Ollama).
- Your own key: in the window (stored in `~/.config/brusso/ai.json` **without
  encryption**, permission 0600), or `ANTHROPIC_API_KEY` / `OPENAI_API_KEY`.
  For Anthropic, signing in with `ant auth login` also works
  (`ant` CLI: https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart).
- What is sent: method, URL, header names, body, the current text and (if
  you tick it) the last response. Header and query values, auth and secret
  variables are not sent. If you typed a token by hand in the body or URL path,
  it is sent.
- **Not tested with a real AI**, only with a fake server.
- **Autocomplete** (as in Bruno): in the Settings of this same window, turn on
  **Suggest while typing…** (off by default). When you pause
  in the script or tests editor, dimmed text appears, and **Tab** accepts it.
  The default model for Anthropic is `claude-haiku-5-5`. Each request is
  charged to your key. Errors are not shown: check the key with
  **Generate**.

</details>

<details>
<summary><b><code>brusso run</code> (terminal and CI)</b></summary>

```bash
cd my-collection
brusso run --env local --csv-file-path users.csv --reporter-junit report.xml
brusso run users -r --bail --reporter-html report.html
```

- Options like `bru run`: `--env`, `--env-var`, `--global-env`, `-r`,
  `--csv-file-path`, `--json-file-path`, `--iteration-count`, `--delay`,
  `--bail`, `--tags`, `--exclude-tags`, `--tests-only`, `--insecure`, `--cacert`,
  `--disable-cookies`, `--noproxy`, `--env-file`, `--client-cert-config`,
  `-o`/`-f`, `--reporter-json/junit/html`,
  `--reporter-skip-…`. All of them: `brusso run --help`.
- Exit code: `0` everything passed, `1` a request, assertion or test failed.
- In scripts: `bru.runner.iterationData.get/has/unset`, `iterationIndex`,
  `totalIterations`. Data file values take priority over other variables.
- The report masks secret variables, `.env` values and the
  `Authorization`/`Cookie` headers with `********` (Bruno does not mask
  headers). A response body may contain a token: check it before
  sharing or pass `--reporter-skip-body`.
- Secrets saved in the app are used; in CI,
  pass them with `--env-var name=value`.
- In CI without graphical dependencies: `cargo build --release -p brusso-run`
  (`target/release/brusso-cli run …`).
- The report format is close to Bruno's, but not identical.

</details>

<details>
<summary><b>Script, Assert, Tests</b></summary>

- Objects: `bru`, `req`, `res`, `test`, `expect`, `assert` (chai), `console`.
- `bru.sendRequest`, `bru.runRequest`, `bru.sleep`, `bru.setVar/setEnvVar/…`.
- `require`: `chai`, `lodash`, `crypto-js`, `moment`, `uuid`, `nanoid`, `axios`
  (a simple shim) and `.js`/`.json` files inside the collection.
- Scripts run in a sandbox: they have no access to files outside the collection. But they
  can send requests, so **a script in someone else's collection
  can send your variables and secrets outside**. Before Send, read it
  or turn scripts off in Settings.
- `bru.setEnvVar` lasts only until the app is closed; it is not written to a file.
- Not available: other npm packages, `jsonSchema`, `bru.visualize`, `res.jq`,
  `bru.cookies.jar()`, `req.onFail`.

</details>

<details>
<summary><b>Form-data (<code>multipartForm</code>)</b></summary>

In **Body** → **multipartForm**: **Text** and **File** fields, a checkbox to
enable/disable, Content-Type (if empty, for a file it is determined from the
extension).

- **Browse…** picks a file. On Linux this needs `xdg-desktop-portal`;
  if it is missing, type the file path by hand.
- Several files in one field are separated by `|` (`a.png|b.png`).
- A relative path is resolved from the collection folder. A file inside the collection is saved
  as a relative path.
- As in Bruno, `{{var}}` works in the value and file path, but not in the field name.
- Files are read fully into RAM when sending.
- A `.bru` in someone else's collection can point to a file outside the folder.
  Look at the file paths before **Send**.

</details>

<details>
<summary><b>YAML format (OpenCollection)</b></summary>

- Tested with files written by Bruno's own library
  (`@usebruno/filestore` 0.15.0), and Brusso's files can be read by that same
  library. Not tested with the Bruno app itself.
- On save, only the changed part is rewritten. `examples`,
  `description` and unknown keys stay.
- **`#` comments in a changed file are lost.**
- Converting a `.bru` collection to YAML is not available in Brusso yet.

</details>

<details>
<summary><b>How saving works</b></summary>

- In `.bru`, the blocks you did not change (including unknown ones) stay byte for
  byte.
- A changed block is rewritten: empty lines and spacing inside
  it take Bruno's standard form.
- The new text is parsed again before it is written. If it does not match the request on
  screen, the file is left untouched and an error is shown.
- Writing is atomic: first a temporary file, then a rename. Permissions and
  symlinks are kept.
- If another program has changed or deleted the file, Brusso does not write it
  until you choose **Overwrite file** or **Discard my edits and
  reload**.
- A read-only file is not written.

</details>

<details>
<summary><b>Differences from Bruno</b></summary>

- A redirect to another host does not carry the `Authorization` header unless
  `forwardAuthorizationHeader: true` is set (Bruno carries it by default).
- `{{process.env.X}}` is taken only from the collection's `.env`, not from the
  system environment.
- OAuth 2 authorization code/implicit: the sign-in page opens in the system
  browser, and the callback URL must be `http://localhost:PORT/...`.
- Secret variables are stored in `~/.config/brusso/secrets.json` **without encryption**
  (permission 0600).
- Drag-and-drop in the sidebar works only within one collection.
- Colors, sizes, padding and margins are taken from Bruno's code, and the icons are
  Tabler (the same set Bruno has): `THIRD_PARTY_NOTICES.md`. But the UI
  is built with GPUI, not HTML, and has not been compared side by side with an open
  Bruno, so small differences are possible.
- Bruno's font (Inter) is built into the app; you do not need to install it.

</details>

<details>
<summary><b>Not available yet</b></summary>

- Mock rules; Apps inside the app.
- On `kill` or when logging out of the system, the prompt about unsaved changes
  does not appear.

</details>

<details>
<summary><b>About the <code>.bru</code> format</b></summary>

Bruno's official documentation says that `.bru` is deprecated, support ends in
January 2028, and new collections are created with YAML (OpenCollection).
Brusso reads and writes both.

</details>

## Crates

| Crate | What it does |
|---|---|
| `crates/brusso-bru` | `.bru` parser and serializer, lossless file updates |
| `crates/brusso-http` | `{{var}}`, body, auth, redirect, cookies, sending (`reqwest`/`tokio`) |
| `crates/brusso-script` | Script, test, assert and vars in QuickJS (`rquickjs`) |
| `crates/brusso-run` | Collection, inheritance from collection/folder, running requests, Runner, settings |
| `crates/brusso-ui` | The desktop app with `gpui =0.3.0` and `gpui-component =1.2.0` |

## Third-party libraries

`crates/brusso-script/vendor/` contains copies of chai 4.5.0, lodash 4.17.21, crypto-js
4.2.0 and moment 2.30.1 (all MIT, license texts in the same folder).

Other third-party parts (Bruno, Inter, Tabler Icons): [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
