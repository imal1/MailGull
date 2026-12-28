# MailGull 开发及验证

所有命令都在仓库根目录执行。发行程序与开发工具分开构建，测试和基准入口只在显式启用 `ui-tests` 时编译。调试构建与 `ui-tests` 支持 `MAILGULL_HOME`，不带测试功能的发行构建始终使用系统主目录。

## 应用级网页登录

这些参数用于构建应用，用户界面不接受开发者凭据。发行维护者需完成相应服务商的应用注册、权限审核和真实账号验收。未设置有效客户端标识时，应用不会显示对应的网页登录按钮。不要将私密凭据、刷新令牌、下载的 JSON 或个人访问令牌写入仓库或应用包。

- `MAILGULL_GOOGLE_CLIENT_ID` 为 [Google 桌面应用](https://developers.google.com/identity/protocols/oauth2/native-app) 的公开客户端标识。Gmail API 申请 `gmail.modify` 和 `gmail.settings.basic`，邮件协议使用 [XOAUTH2](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol) 的 `https://mail.google.com/` 权限。新授权使用公开客户端流程，不内置密钥。旧账号可以继续用钥匙串里的原凭据刷新。
- `MAILGULL_MICROSOFT_CLIENT_ID` 为 Microsoft Entra 桌面应用的公开客户端标识，回调为 `http://localhost`。个人和企业账号需有相应的[委派权限](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth)，包括 `offline_access`、`SMTP.Send` 和收信协议相应的权限。Outlook 默认使用 `common`，Microsoft 365 默认使用 `organizations`。
- 使用系统浏览器、随机 state、PKCE 和临时本机回调端口。只设置客户端标识并不能证明真实授权可用，打包前还需在具体的服务商环境中完成登录、刷新、撤销及收发验收。


## 从源码构建与复验

需要 Apple Silicon Mac、含命令行工具的 Xcode、Rustup、CMake、Python 3.10 或更新版本。TLS 测试使用系统的 `/usr/bin/openssl`。工具链文件固定 Rust 1.100.0，Cargo.lock 固定依赖。首次构建可能需要从包仓库取得编译依赖。应用运行时无需安装 Rust 或 Python。发行包内置 SQLite 3.54.1，避免依赖不同系统版本的 SQLite。更新此依赖时需同步核对打包脚本中的版本，并验证系统 SQLite 写出的旧邮箱、附件和全文索引可继续使用。

```sh
rustup component add rustfmt clippy --toolchain 1.100.0
MAILGULL_HOME="$(mktemp -d)" cargo run --locked
./scripts/package.sh
./scripts/archive.py
```

签名默认使用 `codesign --sign -`。设置 `MAILGULL_SIGN_IDENTITY` 可指定本机可用的签名身份。构建启用尺寸优化、LTO、符号剥离、编译路径映射和运行时着色器。打包脚本会核对 ARM64 架构、签名和整个 .app 的逻辑字节数，超过 10,000,000 字节时退出失败。

依赖声明以 Cargo 的 macOS arm64 正常依赖树为准。缺少顶层许可文件的包按名称和精确版本在 [补充声明](../resources/notices/sources.json) 中关联上游资料。对只声明 MIT 或同时提供 MIT 选项的包，保留清单里的作者、仓库及许可类型，并附 MIT 条款。更新依赖时需复核缺失的声明。生成过程不访问网络。

## 自动化测试与覆盖率

[GitHub Actions](https://github.com/imal1/MailGull/actions/workflows/quality.yml) 在推送到 `main`、提交拉取请求和手动运行时检查以下条件。

- 默认配置和 `ui-tests` 配置都通过 Clippy 零警告检查，并通过 rustfmt。
- 执行 Rust 测试、macOS 原生接口测试、WebKit 外部请求拦截、双账号回环 TLS 收发和至少 37 个 Metal 窗口画面检查。测试在临时目录中使用合成邮件，模拟远端服务，无需个人凭据。
- `src/` 的 Rust 和 Objective-C 总行覆盖率至少为 **98%**。Gmail、OAuth、凭据、IMAP、SMTP、协议传输、两类收发队列、同步、MIME、存储与更新等 12 个关键文件各自至少为 **95%**。文件名单见 [coverage_report.py](../scripts/coverage_report.py)。
- 签名后的 arm64 应用包不超过 10,000,000 字节，版本与 Cargo 一致。解压后复核签名、架构、系统库、允许的文件清单和文件摘要，拒绝开发参数，验证单实例锁和测试目录隔离。经过校验的 ZIP 会在临时目录中覆盖模拟旧版，并检查更新后的签名和版本。GitHub 托管的 macOS 运行器还会在独立主目录中启动解压后的发行程序，按进程核对可见窗口、实例锁和新建的本地邮箱。字体、查询和索引自检使用独立的测试构建。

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
cargo build --locked --features ui-tests --bin mailgull
python3 scripts/check_startup.py
./scripts/measure.py --visible
```

以上命令使用独立测试构建。可见窗口测量需先执行完整验证，并在可见且已解锁的桌面运行，以记录 GPUI 下一帧回调。默认离屏测量包括原生窗口的 Metal 绘制和读回，不需要截取桌面。

如需核对实际显示，在已解锁并且窗口可见的 Mac 上执行下面的命令。它会从测试构建启动独立的合成邮箱测试窗口并在本机生成轨迹。打开轨迹，按 MailGull 进程筛选，查看 MailSearch 区间对应的 Metal 提交以及显示表面的呈现时间。缺少呈现事件时保留未验证状态。原始轨迹可能含本机进程信息，仅用于本地检查。

```sh
cargo build --locked --release --features ui-tests --bin mailgull
trace_dir="$(mktemp -d "$PWD/target/display-XXXXXX")"
xcrun xctrace record --template 'Metal System Trace' --instrument 'Points of Interest' \
  --time-limit 40s --output "$trace_dir/display.trace" \
  --env "MAILGULL_HOME=$trace_dir/home" --env "MAILGULL_BENCH_DB=$PWD/target/perf-100000.sqlite" \
  --launch -- "$PWD/target/release/mailgull" --bench-ui
```

详细结果见 [验收记录](VALIDATION.md)。`reports` 保存样本、签名清单、原生窗口画面、日志、源码 ZIP 和验证材料 ZIP。`dist` 只保存应用、`MailGull-arm64.zip` 和 `SHA256SUMS`。正式发布只上传后两个文件，源码由 GitHub 按版本标签提供。
