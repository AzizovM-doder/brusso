# Brusso ↔ Bruno: part-by-part list

Method (as in [RSCode](https://github.com/rokartur/rscode)): every part of Bruno
is on this list, and a part counts as **1:1** only after a pixel-by-pixel
comparison.
Compared against: `usebruno/bruno`, commit `3019c0b`.

States:

- **Code**: built from Bruno's code and checked against it, but not by pixel.
- **Partial**: exists, but has not been fully compared with Bruno's code, or differs.
- **Missing**: not built yet.
- **1:1**: passed the pixel comparison.

No part is **1:1** yet: the pixel comparison with the real Bruno has not started.
Even after it, the edges of letters (anti-aliasing) may differ, because Bruno
draws with Chromium and Brusso with GPUI.

## Shell

| Bruno part | State | What differs |
| --- | --- | --- |
| AppTitleBar | Code | |
| StatusBar | Code | No Notifications |
| Devtools: Console, Network | Code | No Performance or Terminal |
| Theme: Light, Dark, System | Code | No theme variants (catppuccin, pastel, etc.) |
| Sidebar: header, tree, menu | Code | No Sort, Open in Terminal, Info or Ignore |
| Sidebar: API Specs, Mock Servers | Missing | |
| WorkspaceSidebar, ManageWorkspace, WorkspaceHome | Missing | |
| StartPage | Code | Text and logo are Brusso's |
| WelcomeModal, Toast, Notifications | Missing | Messages appear in the status bar |

## Tabs and request

| Bruno part | State | What differs |
| --- | --- | --- |
| RequestTabs | Partial | No right-click menu |
| CollectionHeader | Code | No Variables sidebar, JS sandbox or AI sidebar |
| EnvironmentSelector | Code | No environment colors |
| QueryUrl, SendButton | Partial | Pasting cURL into the URL is untested |
| ResponsiveTabs (pane tabs) | Code | |
| QueryParams, RequestHeaders, Vars (EditableTable) | Partial | No BulkEditor, row reordering or DataType |
| RequestBody, FormUrlEncoded, Multipart, File | Partial | |
| Auth (all types) | Partial | EdgeGrid and OAuth1 untested |
| Script, Tests, Assertions, Docs | Partial | |
| Request Settings | Partial | |
| GraphQL, gRPC, WebSocket | Partial | QueryBuilder and GrpcurlModal untested |

## Response

| Bruno part | State | What differs |
| --- | --- | --- |
| Placeholder | Code | |
| StatusCode, ResponseTime, ResponseSize | Code | |
| ResponseHeaders | Code | |
| QueryResult (JSON, Raw, Preview) | Partial | No filter or XML/hex view |
| ResponsePaneActions | Partial | Menu only, no side icons |
| Timeline, TestResults | Partial | Plain text look |
| ResponseExample | Partial | Not shown in the sidebar |
| LargeResponseWarning, NetworkError, ResponseErrorsCard | Partial | |

## Screens and dialogs

| Bruno part | State | What differs |
| --- | --- | --- |
| Modal (base) | Code | No animation |
| Preferences | Code | No AI, Cache, Beta or Client Certificates |
| CollectionSettings, FolderSettings | Partial | Overview, Presets and Protobuf are not on the same page |
| Environments (editor) | Partial | No .env file editor |
| RunnerResults | Partial | |
| Cookies | Partial | |
| GlobalSearchModal | Partial | |
| NewRequest, NewFolder, NewCollection | Partial | |
| Import, Export (ShareCollection) | Partial | |
| GenerateDocumentation, CodeSnippet (Generate code) | Partial | |
| Git | Partial | Bruno's open-source version does not have this UI |
| MockServer, OpenAPISync, ApiSpec | Partial | Mock server only |
| AiChatSidebar, AIAssist | Partial | Script helper and autocomplete only |
| VariablesSidebar | Missing | |
| ChangelogTab, MigrationModal, YmlMigration | Missing | |
