# MailGull

MailGull 是面向 Apple Silicon 的简体中文原生邮件客户端。使用 Rust 2024、gpui-fast 0.1.24 和系统 SQLite FTS5。支持在本机导入邮件，也可在用户授权后直连 Gmail API 或通过 IMAP、POP3 与 SMTP 收发普通邮件。应用没有自建后端、遥测、模型下载或远程图片刷新服务。MailGull 是独立客户端，与 Google 无隶属关系。

## 启动

在 macOS 14 或更新版本上打开已有的 `dist/MailGull.app`。也可以解压 `dist/MailGull-arm64.zip` 并将应用拖到“应用程序”。当前使用本机 ad hoc 签名，未做 Apple 公证。其他机器的 Gatekeeper 可能会限制启动，建议在目标 Mac 上从本仓库构建，或用自己的 Developer ID 签名。

```sh
open dist/MailGull.app
```

首次运行进入空的本地邮箱。点“导入邮件”或直接拖入 `.eml`、`.mbox` 文件即可离线阅读与检索。

所有账号都可离线阅读已缓存的内容。本地邮箱可以写草稿，外发需要选择已连接的邮箱账号。点击头像可切换账号。通过系统打开 mailto 链接只会建立草稿，不接收链接携带的本地附件路径，也不会直接发送。应用不主动更改系统默认邮件程序。

## 添加普通邮箱

在首次启动页、头像菜单或“设置”中点击“添加普通邮箱”。地址识别只在本机运行，不向第三方发送邮箱地址。企业自有域名可直接选择管理员指定的服务商。初次使用请先在服务商网页端开通所需的收信协议和 SMTP，按其要求生成客户端授权码或 App 专用密码。

1. 输入地址，选择 IMAP 或 POP3。需要在多台设备间同步已读和星标时优先使用 IMAP。iCloud 提供 IMAP 选项。
2. 打开“服务器设置”核对收信和发信服务器、加密方式、端口和登录名。自定义域名带出的地址是建议值。自定义连接或更改预设后需要手动勾选核对确认。更改登录名、地址或端口会清空已输入的密码。若发信使用独立凭据，请勾选“SMTP 使用独立密码”。
3. 点“测试连接”验证收信登录、读取收件箱权限和 SMTP 认证。测试不发信，不创建账号，不保存新凭据。OAuth 测试会在浏览器中请求授权，服务商可能记录此次授权。点“连接邮箱”才保存凭据并同步。进入设置可复验已保存的连接，或修改配置后重新验证。
4. 默认直连授权的邮件服务器。SSL/TLS 在连接时握手，STARTTLS 在登录前升级加密，POP3 使用 STLS。两种方式都校验证书及主机名，要求 TLS 1.2 或以上。升级失败会停止，不能绕过证书检查。应使用服务商证书上的正式域名。可参考 [RFC 8314](https://www.rfc-editor.org/rfc/rfc8314)。

### 服务器预设

下表列出应用内的推荐初值。IMAP 默认端口为 993，POP3 为 995，均使用直接 TLS。在手动设置中切换到 STARTTLS 时，IMAP 默认填 143，POP3 填 110。SMTP 的 465 和 994 使用直接 TLS，587 使用 STARTTLS。实际可用协议和端口以账号所属区域、服务商与企业管理员的设置为准。

| 邮箱 | IMAP | POP3 | SMTP | 认证 |
| --- | --- | --- | --- | --- |
| [QQ、Foxmail](https://service.mail.qq.com/detail/0/310) | imap.qq.com | pop.qq.com | smtp.qq.com 465 | 客户端授权码 |
| 网易 163 | imap.163.com | pop.163.com | smtp.163.com 465 | 客户端授权码 |
| 网易 126 | imap.126.com | pop.126.com | smtp.126.com 465 | 客户端授权码 |
| Yeah.net | imap.yeah.net | pop.yeah.net | smtp.yeah.net 465 | 客户端授权码 |
| [Outlook、Hotmail、Live](https://support.microsoft.com/en-us/office/pop-imap-and-smtp-settings-for-outlook-com-d088b986-291d-42b8-9564-9c414e2aa040) | outlook.office365.com | outlook.office365.com | smtp-mail.outlook.com 587 | Microsoft OAuth |
| [Microsoft 365](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth) | outlook.office365.com | outlook.office365.com | smtp.office365.com 587 | Microsoft OAuth |
| [iCloud、me.com、mac.com](https://support.apple.com/en-us/102525) | imap.mail.me.com | 不支持 | smtp.mail.me.com 587 | App 专用密码 |
| 腾讯企业邮 | imap.exmail.qq.com | pop.exmail.qq.com | smtp.exmail.qq.com 465 | 企业客户端凭据 |
| 网易企业邮 | imap.qiye.163.com | pop.qiye.163.com | smtp.qiye.163.com 994 | 企业客户端凭据 |
| [阿里邮箱个人版](https://help.aliyun.com/zh/document_detail/465307.html) | imap.aliyun.com | pop3.aliyun.com | smtp.aliyun.com 465 | 个人客户端凭据 |
| [阿里企业邮箱](https://help.aliyun.com/zh/document_detail/36576.html) | imap.qiye.aliyun.com | pop.qiye.aliyun.com | smtp.qiye.aliyun.com 465 | 企业客户端凭据 |
| [Gmail 协议模式](https://developers.google.com/workspace/gmail/imap/imap-smtp) | imap.gmail.com | pop.gmail.com | smtp.gmail.com 465 | Google OAuth 或应用专用密码 |
| 自定义 | 手动核对 | 手动核对 | 手动核对 | 用户名与密码或授权码，可单设 SMTP |

- 阿里邮箱按地址区分个人与企业配置。iCloud 收信默认使用地址中 @ 前的部分，发信使用完整地址。收信登录名也可按 [Apple 指引](https://support.apple.com/en-us/102525)改为完整地址。
- Microsoft 账号需要在 Entra 注册公开的移动和桌面应用，允许相应账号类型和回调 URI `http://localhost`。填写应用程序的客户端 ID，无需客户端密钥。Outlook 默认租户为 `common`，Microsoft 365 为 `organizations`，也可用 `consumers` 或具体租户 GUID。若企业关闭了 SMTP AUTH、IMAP 或 POP，需由管理员决定是否开放。客户端通过[授权码与 PKCE](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow)申请 `offline_access`、`SMTP.Send` 及收信协议对应的 `IMAP.AccessAsUser.All` 或 `POP.AccessAsUser.All` [委派权限](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth)。仅支持表中的公开 Microsoft 邮件服务端点，不包含 EWS、Graph 或独立主权云。
- Gmail 协议模式在测试或连接时选择 Google 桌面客户端 JSON。[XOAUTH2](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol) 使用 `https://mail.google.com/` 权限。也可以选择应用专用密码。Microsoft 和 Google 的访问令牌只用于相应服务商的指定服务器和加密端口。要使用 Gmail 服务端标签、过滤器、跨设备草稿或自动回复，请用独立的“连接 Gmail”入口。
- 同一地址使用一份本机缓存。为避免身份混用，已有 Gmail API 缓存的地址不能直接改接普通协议，反向也一样。普通账号修改收信来源会保留旧来源的邮件，新来源独立同步，可能看到相同内容。更换配置前需处理积压的发信及同步任务。

### 同步、发送与故障恢复

- IMAP 读取可访问的服务器文件夹并在本机建索引。按来源、文件夹、UIDVALIDITY 和 UID 识别邮件。支持 CONDSTORE 增量标志、普通 UID 核对、[ESEARCH](https://www.rfc-editor.org/rfc/rfc9051.html) 和下载中断后的续传。读取正文使用 BODY.PEEK，打开邮件才标为已读。同步失败保留上次完整快照中的邮件。超出 64 MiB 的邮件跳过并显示数量。
- 服务器自定义文件夹显示在“服务器/…”下，可按中文名称检索，例如 `label:服务器/项目/设计 is:starred`。服务器支持 [MOVE](https://datatracker.ietf.org/doc/html/rfc6851) 且提供目标文件夹时，可以在更多操作中移动邮件。已读、星标、归档、垃圾邮件、回收站和恢复收件箱受服务器能力与可写权限限制。未支持的操作提示仅在本机更新。客户端不会使用全局 EXPUNGE 清空服务器邮件。
- POP3 按 UIDL 增量收取收件箱。服务器没有 UIDL 时用 TOP 和大小或完整内容指纹进行去重，可能重复传输数据。不会发送 DELE。标记、归档、回收站和已发送记录保留在本机。服务商自己的 POP 策略仍可能在取信后归档或移除原件，请先核对网页端设置。
- 普通账号的规则、手动标签、草稿和提醒在本机保存。新邮件可触发本地过滤，支持映射的 IMAP 标志会进入同步队列。编辑 IMAP 服务器草稿时创建本机副本，保留原稿。发件箱提供失败原因、重试及针对标记、移动或追加副本的“仅保留本机”操作。
- SMTP 只有在用户发起发送或定时任务到期后才提交。密送地址保留在 SMTP 信封和本机私有副本中，发往收件方及 IMAP 追加的 MIME 中移除密送头。收件人被拒绝时停止提交正文。若已交付正文但回执不明确，暂停自动重发。请在发件箱点核实，检查已发送文件夹或向收件人确认后再决定是否重试。
- 自定义 IMAP 账号默认勾选“向已发送文件夹追加副本”。若服务商自动归档已发送邮件，可取消勾选。追加前先按 Message-ID 在已发送文件夹核对。追加失败只重试追加任务。SMTP 成功后即使本机入库失败也不会再次投递。
- 断开连接删除当前账号在本机保存的凭据，保留已下载的邮件和索引。需要撤销服务商授权时，还应在相应账号的安全设置中撤销 OAuth 授权或客户端专用密码。

## 连接 Gmail API

在 Google Cloud 的项目中启用 Gmail API，设置 OAuth 同意屏幕和测试用户，创建应用类型为“桌面应用”的 OAuth 客户端，并下载客户端配置 JSON。请妥善保存该文件，避免放到源码目录。详细配置参阅 [Google 的桌面 OAuth 指南](https://developers.google.com/identity/protocols/oauth2/native-app)。

正常启动应用，在头像菜单或“设置”中点击“连接 Gmail”，选择包含 `installed` 字段的 JSON，在系统浏览器确认授权。授权使用 PKCE、随机 state 和仅监听 IPv4 回环地址的临时端口。所需权限为 `gmail.modify` 与 `gmail.settings.basic`，涵盖读取和发送邮件、修改标签、过滤器和外出回复。Google 测试用户、账号管理员或 API 配额限制可能影响授权和同步。

- 首次登录按页下载原始 MIME，在本机建立索引。中途退出后会继续未完成的快照。随后使用 `historyId` 更新，游标失效时执行全量核对。收到可解码且大小在限制内的原始数据时，无法解析的 MIME 会以原始 EML 附件保留。缺失的原始内容或 Base64 错误会暂停同步并保留游标。参考 [Gmail 同步指南](https://developers.google.com/workspace/gmail/api/guides/sync)。
- 连接期间账号后台轮询，刷新按钮可以触发同步。断网时保留邮箱状态和队列。删除、归档和标签变更先写入本机，随后直接提交给该邮箱。网络异常和积压任务可在发件箱检查。
- 断开账号会移除本机保存的 Gmail 登录凭据，保留本机邮件文件。需要撤销 Google 侧授权时，请在 Google 账号的第三方连接管理中操作。
- 从 EML 或 MBOX 导入的本地邮件不会自动上传到 Gmail。来自 Google Takeout 的 `X-Gmail-Labels` 会恢复到对应本地标签。重复导入相同原始邮件不会新增副本。批量导入对新增、重复及因无法读取、过大或格式异常跳过的邮件分别计数。MBOX 中的坏记录不会中断后续邮件的导入。

## 收件箱和阅读

主界面包含主要、社交、推广、更新、论坛五类。Gmail 账号使用已有分类，未分类的邮件归入主要。点击主题打开会话，按时间展开来信和历史引用。搜索后优先展开命中的邮件，每封都能查看地址与邮件编号、回复全部或转发。可在列表工具栏切换分栏阅读，在设置中切换深色模式、紧凑密度和通知。未读角标显示当前账号的未读收件箱数量。

勾选会话可批量标记、归档、移入垃圾邮件或回收站。右键星标可选择 12 种颜色和符号。用 `工作/评审` 创建嵌套标签，在侧栏悬停或右键编辑名称和颜色。[Gmail 标签列表](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.labels/list) 默认省略颜色，应用分批读取[标签详情](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.labels/get)并缓存。因此其他设备的颜色变更可能稍后显示。移除标签不删除邮件，仍被过滤器使用的标签需先解除关联。更多菜单提供重要、忽略、恢复收件箱等操作。稍后提醒会暂时移出收件箱，到期后本机任务将邮件移回。

通过设置创建过滤器。本地邮箱的规则应用于后续导入，Gmail 规则通过 [过滤器 API](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.settings.filters) 保存，创建和移除需要连接网络。每条 Gmail 规则最多添加一个自定义标签，详见 [Gmail 过滤器操作说明](https://developers.google.com/workspace/gmail/api/guides/filter_settings)。本机过滤器可同时添加多个标签。外出自动回复由用户主动设置并交给 Gmail 生效。订阅管理汇总包含 List-Unsubscribe 的邮件，mailto 退订只建草稿，HTTPS 退订只复制链接。

默认以文本阅读。HTML 预览使用独立的非持久化 WebKit 窗口，只保留允许的标记和内嵌图片，限制脚本、框架、远程资源和自动导航。外部 HTTPS 链接需再次确认。附件可用 macOS Quick Look 预览或另存，写文件时应用安全名称和系统邮件附件隔离标记。

## 撰写与发送

- 写信窗口提供收件人建议、抄送、密送、签名、纯文本与富文本切换、加粗、斜体、下划线、删除线、预览和拖入附件。建议来自当前邮箱的历史通信，未读取 macOS 通讯录。选择或拖入文件后，应用在当前账号的草稿目录保存独立副本。点击文件名可预览，修改原文件不会改变已附加的内容。移除附件、丢弃草稿或确认投递后会清理草稿副本。
- 正文、收件人和主题修改后自动保存本地草稿。用户明确点击同步草稿才上传到 Gmail。再次上传或发送已关联的草稿前，检查服务器版本，检测冲突时保留本机版本。编辑已有 Gmail 草稿时，会在纯文本与 HTML 内容一致的范围内恢复粗体、斜体、下划线和删除线。复杂布局、嵌入对象及自定义字体无法完整复原。同步前请核对，或点击“解除关联”保留原稿。见 [Gmail 草稿说明](https://developers.google.com/workspace/gmail/api/guides/drafts)。
- 发送前把完整 MIME 快照写入持久化发件箱。默认等待 10 秒，可在设置更改撤销期。定时发送使用本机时区和任务队列，应用退出、设备睡眠或断网时，恢复运行后再检查任务。关机期间无法按时投递。撤销会恢复草稿。明确未连接成功时会继续自动重试，在发件箱可看到等待联网状态。手动刷新可立即重试已到期的离线任务。
- 未收到明确投递结果时，发件箱会要求核实，使用原邮件 Message-ID 检查已发送文件夹。用户确认前不重复投递。邮件内容与附件上限还受账号服务商限制。当前版本限制单封导入为 64 MiB，撰写附件合计为 25 MiB。

常用快捷键包括 `⌘N` 写信、`⌘F` 搜索、`⌘回车` 发送、`Esc` 保存并关闭撰写或退出当前面板。列表聚焦后使用 `J` 和 `K` 移动，`O` 打开，`X` 选择，`S` 星标，`E` 归档，`R` 回复，`A` 回复全部，`F` 转发。窗口顶部帮助按钮可查看内置搜索示例。

## 邮件搜索

支持 [Gmail 公开的邮件搜索运算符](https://support.google.com/mail/answer/7190?hl=zh-Hans)。输入时本地查询，回车确认并记入当前账号历史。可用上下键选择历史、地址或匹配的会话，按回车打开，点击搜索框右侧的筛选按钮组合高级条件，并在时间与相关性排序间切换。高级搜索会回填已有条件，复杂表达式保留在“包含字词”中。条件标签只移除独立条件，保留引号内的内容和 OR 分组。

```text
from:me to:team@example.test newer_than:7d
{from:amy@example.test from:bob@example.test} -in:trash
subject:(预算 OR 评审) is:unread has:attachment filename:pdf
label:"工作/财务" after:2026/01/01 before:2027/01/01 larger:1M
"项目 AROUND 6 评审" -is:starred
header:X-Project:MailGull in:anywhere
```

- 地址与标头包括 `from:`、`to:`、`cc:`、`bcc:`、`deliveredto:`、`list:`、`rfc822msgid:`、`header:名称:值`。`me` 展开到已知账号和别名。本地邮箱可在设置中输入自己的地址。
- 内容与组合包括 `subject:`、`body:`、`filename:`、引号、`+`、`-`、`AND`、`OR`、`()`、`{}`、`AROUND`。给完整的邻近表达式加双引号会限制词序。中文按字维护位置索引，英文使用标准化词项。批量建索引时还会从邮箱中选出常见词和相邻短语，通过 FTS5 精确计算匹配的邮件编号。新到邮件与改写过的内容直接查 FTS5。这个可选索引的位图最多占用 12 MiB，保存在本机邮箱数据库中。识别文本附件及可提取文字的 PDF，不做图片 OCR。
- 日期包括 `after:`、`before:`、`older:`、`newer:`、`older_than:` 和 `newer_than:`。使用本机日历边界或 Unix 秒。相对时间单位为 d、m 和 y。`size:`、`larger:`、`smaller:` 支持字节及 K、M、G。
- 状态包括 `is:`、`in:`、`label:`、`category:` 和 `has:`。支持已读、未读、星标及各色符号、重要、归档、稍后提醒、忽略、用户标签、加密邮件标志、文件和文档链接、购买与预订。默认排除垃圾邮件和回收站，可用 `in:anywhere` 包含。文档及视频链接仅作邮件内容识别，不接入相应云服务。
- 打开较大的本地邮箱时，后台会在加载索引的同时，通过单独的只读连接预读最近邮件的标志列，让系统缓存对应的数据页。仅在数据库文件达到 16 MiB 后启用，最多访问 16,384 条，每行检查 60 毫秒预算。出现新查询或切换账号后会停止。预读不读取正文和附件，不保存查询结果，不影响排序。
- 先匹配邮件，再合并会话。多个肯定文本条件可以分布在同一会话的多封可见邮件中，否定状态按单封判断。相关性结合主题、重要程度、星标、阅读历史、参与人和时间。私有排名、服务端语义推断、时区和别名可能导致结果与网页版不同。参见 [Gmail API 与网页搜索的差异](https://developers.google.com/workspace/gmail/api/guides/filtering)。

## 本机智能功能

模型权重和推理服务由使用者在本机提供。打开“设置 → 本机模型”，输入兼容 OpenAI 协议的基础地址，如 `http://127.0.0.1:3425/v1`，根据需要填写密钥。读取列表只请求 `GET /v1/models`。填写固定的本机模型名，确认推理进程不会调用远程服务、不会回退到云端，再勾选本机推理确认并保存。改变地址或模型名需要重新确认。

客户端只接受 `127.0.0.1`、`[::1]` 和转换为 IPv4 回环地址的 `localhost`，禁用重定向，不接受自动路由组 `group/`。回环地址只能约束首跳，本地网关自身的后续转发无法由客户端验证。列表可用不代表模型在本机运行。默认未开启邮件推理。请求为 `POST /v1/chat/completions`，支持 SSE 或整包返回。

智能搜信先用本地规则识别常用时间、附件和邮件状态。启用模型后，可进一步解析查询并基于首屏前 20 个来源生成带编号的回答。单封或会话可生成摘要、建议回复和译文。会话最多使用最近 10 封，AI Inbox 使用最近 32 封可见收件箱邮件，按来源显示待办、优先级、主题和本机完成状态。写信时可以请求续写、润色、精简、改写及校对，按 Tab 或点击采纳才写入正文。模型没有发送权限。传统搜索和邮件阅读不依赖模型。

订单和配送、航班及住宿、账单、活动和票务卡片来自邮件中的 JSON-LD、Microdata、日历附件和正文。后续通知可更新同一记录，原邮件仍可访问。可手动请求本地模型补充提取并确认卡片。账单等提醒可安排本地通知。状态随邮件更新，不向商家、航司、物流或银行查询。

动态邮件使用受限的 [AMP 邮件组件](https://amp.dev/documentation/guides-and-tutorials/learn/email-spec/amp-email-components/) 子集，支持折叠面板、轮播、文本、选择、单选、多选及本地校验。不运行 AMP 脚本，不提交表单或加载远程动态列表。依赖远程数据的组件退回静态内容。

## 版本升级

应用支持通过 GitHub Releases（`imal1/MailGull`）检测新版本、校验下载并自动替换重启。默认在正常启动后延迟检查一次，也可在菜单栏“MailGull → 检查更新…”或“设置 → 版本与更新”中手动检查与关闭自动检查。下载时仅允许访问 GitHub 官方 Release API 与资源下载域名，下载令牌不会转发给 CDN 节点；安装前会强制核对 `SHA256SUMS`/GitHub 摘要、`CFBundleIdentifier`、版本号及 `codesign --verify --strict` 签名，再在原目录原子替换并等待旧进程退出后重启。本仓库已公开，检查更新无需配置 GitHub 令牌。

## 数据和兼容性

默认目录为 `~/Library/Application Support/MailGull`。每个账号使用独立的 SQLite 数据库、WAL、搜索索引和附件目录。可设置 `MAILGULL_HOME` 指定独立根目录。普通邮箱的密码、授权码、OAuth 刷新凭据和模型密钥使用本机钥匙串。邮件库、附件、草稿、发件箱和搜索历史以普通本地文件形式保存，没有额外的数据库加密。请使用受保护的 macOS 用户目录并按需启用 FileVault。备份请先退出程序，复制整个数据目录。删除凭据不会删除缓存。

彩色星标、稍后提醒、忽略、待办和定时发送采用本机状态或任务。Gmail 端仅同步公开 API 可表达的标志和操作。客户端不提供网页版专有机密模式、跨设备定时发送或私有排名。没有用于同步的独立后台守护程序。

以下扩展保留待确认，不随应用接入。Meet、Chat、Spaces、Voice、Calendar、预约、Contacts、企业目录、Tasks、Keep、Maps、Drive、Docs、Sheets、Slides、Photos、YouTube、Gemini 跨应用问答、Gmail Live、Workspace 插件、Studio、Google 应用启动器、Google One。

## 从源码构建与复验

需要 Apple Silicon Mac、含命令行工具的 Xcode、Rustup、CMake、Python 3.10 或更新版本。TLS 测试使用系统的 `/usr/bin/openssl`。工具链文件固定 Rust 1.100.0，Cargo.lock 固定依赖。首次构建可能需要从包仓库取得编译依赖。应用运行时无需安装 Rust 或 Python。

```sh
rustup component add rustfmt clippy --toolchain 1.100.0
cargo run --locked
./scripts/package.sh
./scripts/archive.py
```

签名默认使用 `codesign --sign -`。设置 `MAILGULL_SIGN_IDENTITY` 可指定本机可用的签名身份。构建启用尺寸优化、LTO、符号剥离、编译路径映射和运行时着色器。打包脚本会核对 ARM64 架构、签名和整个 .app 的逻辑字节数，超过 10,000,000 字节时退出失败。

## 自动化测试与覆盖率

[GitHub Actions](https://github.com/imal1/MailGull/actions/workflows/quality.yml) 在推送到 `main`、提交拉取请求和手动运行时检查以下条件。

- 默认配置和 `ui-tests` 配置都通过 Clippy 零警告检查，并通过 rustfmt。
- 执行 Rust 测试、macOS 原生接口测试、WebKit 外部请求拦截、双账号回环 TLS 收发和至少 35 个 Metal 窗口画面检查。测试在临时目录中使用合成邮件，模拟远端服务，无需个人凭据。
- `src/` 的 Rust 和 Objective-C 总行覆盖率至少为 **98%**。Gmail、OAuth、凭据、IMAP、SMTP、协议传输、两类收发队列、同步、MIME、存储与更新等 12 个关键文件各自至少为 **95%**。文件名单见 [coverage_report.py](scripts/coverage_report.py)。
- 签名后的 arm64 应用包不超过 10,000,000 字节，解压后复核签名、架构、文件摘要和自检结果，检查未包含测试邮箱数据及测试专用接口。

在可使用图形会话的 Apple Silicon Mac 上运行覆盖率检查。

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked --version 0.9.4
bash scripts/coverage.sh
```

脚本清理旧的覆盖率记录，用 Rust 和 Xcode 各自的 LLVM 工具采集执行数据。按源码路径和行号合并重复记录，排除测试模块、测试夹具、依赖、示例和构建工具。仅声明模块的文件和 SQL 没有 LLVM 可执行行。缺失生产源码报告、忽略测试或实际比率低于门槛都会失败。这里统计可执行行，分支覆盖率单独计算时可能不同。

`reports/coverage/lcov.info` 保存逐行结果，`lines.json` 包含各文件和总数，`tests.json` 列出两个配置下按名称去重的 Rust 测试。脚本分别核对每个测试程序的通过数，发现漏跑、忽略或过滤的测试就会失败。Actions 将测试日志、检查结果和覆盖率报告保存为 `coverage` 构件，保留 14 天。

## 完整验收

```sh
./scripts/verify.py --trace
./scripts/verify.py --offline --trace --models
```

完整验证包括编译检查、测试、原生窗口交互、WebKit 离线阅读与请求拦截、源码统计、十万封合成邮件性能、打包和解压自检。普通邮箱另用两个副本模拟本机并发写入，在更新已读标志和标签的同时输入检索条件，结束后核对数据一致性。这组补测独立列出，不包含服务器访问。性能测试会交替使用八个独立 APFS 副本，对比高频词索引开启和关闭时的首次查询。只对合成测试数据的临时副本执行对照操作。`--trace` 需要完整 Xcode 的 xctrace。脚本按 MailSearch 区间、帧序号及命令缓冲区编号匹配本进程的 GPU 完成时间，另与提交表核对。缺少必要区间、帧、完成事件或多义匹配会使复核失败。`--models` 仅向本机 Magpie 读取模型列表。`--offline` 要求 Cargo 依赖和 Tokei 已缓存，或已有可执行的 Tokei。验证默认使用合成数据和隔离的空目录，不会请求真实邮箱登录。普通邮箱测试仅连接本机动态端口上的临时 TLS 服务，临时根证书只用于测试进程，凭据通过该进程的内存接口保存。Google 和 Microsoft 认证测试使用真实 TCP 回环回调、模拟浏览器和令牌服务，不会打开网页或访问个人凭据。另用两份十万封的合成邮箱副本分别测量 IMAP 和 POP3 配置从编辑搜索框到绘制完成的延迟。

如需复验独立邮件服务器上的六种加密连接，还需 JDK 21 和 [GreenMail Standalone 2.1.19](https://repo.maven.apache.org/maven2/com/icegreen/greenmail-standalone/2.1.19/greenmail-standalone-2.1.19.jar)。测试脚本校验 JAR 的 SHA-256，仅在回环地址启动临时服务器。程序和源码包均不包含 JAR。将下载的文件保存为 `target/interop/greenmail-2.1.19.jar` 后可运行以下命令。

```sh
./scripts/verify.py --offline --trace --models --greenmail target/interop/greenmail-2.1.19.jar
```

测试使用两个模拟账号发信，独立客户端读取收件人和密送方的收件箱，核对回复、附件和邮件头。此检查不覆盖商业邮箱真实登录、服务商配额或企业管理策略。

```sh
MAILGULL_HOME="$(mktemp -d)" ./dist/MailGull.app/Contents/MacOS/MailGull --self-check
./scripts/measure.py --visible
```

第一条命令使用签名后的发行程序自检。第二条命令需先执行完整验证，并在可见且已解锁的桌面运行，以记录 GPUI 下一帧回调。该回调与实体显示器实际呈现有差别。默认离屏测量包括原生窗口的 Metal 绘制和读回，不需要截取桌面。

如需核对实际显示，在已解锁并且窗口可见的 Mac 上执行下面的命令。它会从发行程序启动独立的合成邮箱测试窗口并在本机生成轨迹。打开轨迹，按 MailGull 进程筛选，查看 MailSearch 区间对应的 Metal 提交以及显示表面的呈现时间。缺少呈现事件时保留未验证状态。原始轨迹可能含本机进程信息，仅用于本地检查。

```sh
trace_dir="$(mktemp -d "$PWD/target/display-XXXXXX")"
xcrun xctrace record --template 'Metal System Trace' --instrument 'Points of Interest' \
  --time-limit 40s --output "$trace_dir/display.trace" \
  --env "MAILGULL_HOME=$trace_dir/home" --env "MAILGULL_BENCH_DB=$PWD/target/perf-100000.sqlite" \
  --launch -- "$PWD/dist/MailGull.app/Contents/MacOS/MailGull" --bench-ui
```

详细结果见 [验收报告](VALIDATION.md)。`reports` 保存逐次样本、签名清单、原生窗口画面和测试日志。`dist` 保存应用、应用 ZIP、源码 ZIP、验证材料 ZIP 和 `SHA256SUMS`。第三方组件的上游许可声明在应用资源目录的 `ThirdPartyNotices.txt`。
