# Brusso ↔ Bruno: рӯйхати ҳар қисм

Усул (мисли [RSCode](https://github.com/rokartur/rscode)): ҳар қисми Bruno дар ин
рӯйхат аст ва танҳо баъди муқоисаи пиксел ба пиксел **1:1** ҳисоб мешавад.
Манбаи муқоиса: `usebruno/bruno`, commit `3019c0b`.

Ҳолатҳо:

- **Код**: аз рӯи коди Bruno сохта ва бо он санҷида шуд, вале пиксел не.
- **Қисман**: ҳаст, вале бо коди Bruno пурра муқоиса нашудааст ё фарқ дорад.
- **Нест**: ҳанӯз сохта нашудааст.
- **1:1**: муқоисаи пиксел гузашт.

Ҳоло ягон қисм **1:1** нест: муқоисаи пиксел бо Bruno-и ҳақиқӣ ҳанӯз оғоз
нашудааст. Ҳатто баъди он канори ҳарфҳо (anti-aliasing) метавонад фарқ кунад,
чунки Bruno бо Chromium ва Brusso бо GPUI мекашад.

## Чаҳорчӯба (shell)

| Қисми Bruno | Ҳолат | Чӣ фарқ дорад |
| --- | --- | --- |
| AppTitleBar | Код | |
| StatusBar | Код | Notifications нест |
| Devtools: Console, Network | Код | Performance ва Terminal нест |
| Theme: Light, Dark, System | Код | variant-ҳои theme (catppuccin, pastel ва ғ.) нест |
| Sidebar: header, дарахт, menu | Код | Sort, Open in Terminal, Info, Ignore нест |
| Sidebar: API Specs, Mock Servers | Нест | |
| WorkspaceSidebar, ManageWorkspace, WorkspaceHome | Нест | |
| StartPage | Код | матн ва logo аз они Brusso |
| WelcomeModal, Toast, Notifications | Нест | паём дар status bar меояд |

## Tab-ҳо ва request

| Қисми Bruno | Ҳолат | Чӣ фарқ дорад |
| --- | --- | --- |
| RequestTabs | Қисман | menu-и клики рост нест |
| CollectionHeader | Код | Variables sidebar, JS sandbox, AI sidebar нест |
| EnvironmentSelector | Код | ранги environment нест |
| QueryUrl, SendButton | Қисман | paste-и cURL дар URL санҷида нашуд |
| ResponsiveTabs (tab-ҳои pane) | Код | |
| QueryParams, RequestHeaders, Vars (EditableTable) | Қисман | BulkEditor, ҷойивазкунии сатр, DataType нест |
| RequestBody, FormUrlEncoded, Multipart, File | Қисман | |
| Auth (ҳама намуд) | Қисман | EdgeGrid, OAuth1 санҷида нашуд |
| Script, Tests, Assertions, Docs | Қисман | |
| Settings-и request | Қисман | |
| GraphQL, gRPC, WebSocket | Қисман | QueryBuilder, GrpcurlModal санҷида нашуд |

## Response

| Қисми Bruno | Ҳолат | Чӣ фарқ дорад |
| --- | --- | --- |
| Placeholder | Код | |
| StatusCode, ResponseTime, ResponseSize | Код | |
| ResponseHeaders | Код | |
| QueryResult (JSON, Raw, Preview) | Қисман | filter, XML/hex view нест |
| ResponsePaneActions | Қисман | танҳо menu, icon-ҳои паҳлӯӣ нест |
| Timeline, TestResults | Қисман | намуди матни оддӣ |
| ResponseExample | Қисман | дар sidebar намоён нест |
| LargeResponseWarning, NetworkError, ResponseErrorsCard | Қисман | |

## Экранҳо ва dialog-ҳо

| Қисми Bruno | Ҳолат | Чӣ фарқ дорад |
| --- | --- | --- |
| Modal (асос) | Код | animation нест |
| Preferences | Код | AI, Cache, Beta, Client Certificates нест |
| CollectionSettings, FolderSettings | Қисман | Overview, Presets, Protobuf дар як саҳифа нестанд |
| Environments (editor) | Қисман | .env file editor нест |
| RunnerResults | Қисман | |
| Cookies | Қисман | |
| GlobalSearchModal | Қисман | |
| NewRequest, NewFolder, NewCollection | Қисман | |
| Import, Export (ShareCollection) | Қисман | |
| GenerateDocumentation, CodeSnippet (Generate code) | Қисман | |
| Git | Қисман | Bruno-и OSS ин UI-ро надорад |
| MockServer, OpenAPISync, ApiSpec | Қисман | танҳо mock server |
| AiChatSidebar, AIAssist | Қисман | танҳо ёрдамчии script ва autocomplete |
| VariablesSidebar | Нест | |
| ChangelogTab, MigrationModal, YmlMigration | Нест | |
