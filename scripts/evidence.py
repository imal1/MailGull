#!/usr/bin/env python3
"""Prepare the release report strictly from the current verification run."""
from pathlib import Path
from datetime import datetime
import hashlib
import json
import os
import subprocess


ROOT = Path(__file__).resolve().parents[1]
os.chdir(ROOT)
REPORTS = ROOT / "reports"


def read(name):
    return json.loads((REPORTS / f"{name}.json").read_text())


def write(name, data):
    (REPORTS/f"{name}.json").write_text(json.dumps(data, ensure_ascii=False, indent=2))


def command(*argv):
    return subprocess.check_output(argv, text=True).strip()


def require(value, label):
    if not value:
        raise SystemExit(f"Missing or inconsistent evidence for {label}")


def bench(label, stats, note):
    fields = {"P50": "p50", "P95": "p95", "P99": "p99", "最大值": "max"}
    return {"name":label,"metrics":{k:round(stats[v], 3) for k,v in fields.items()},
            "context":f'{stats["n"]} 次 · {note}'}


def stats_line(label, stats):
    return (f'- {label}共 {stats["n"]} 次，P50 为 {stats["p50"]:.3f} ms，'
            f'P95 为 {stats["p95"]:.3f} ms，P99 为 {stats["p99"]:.3f} ms，'
            f'最大值为 {stats["max"]:.3f} ms。')


def join_ms(items):
    return "、".join(f"{x:.1f}" for x in items)


def digest(paths):
    value = hashlib.sha256()
    for path in sorted(paths):
        value.update(str(path).encode()+b"\0")
        value.update(hashlib.sha256(path.read_bytes()).digest())
    return value.hexdigest()


steps = read("verification")
done = {item["name"] for item in steps if item["exit"] == 0}
require({"format","lint","lint-qa","rust-tests","rust-ui-tests","coverage-gate","bridge","startup","ui","language","engine","render","mail-render","package","roundtrip","upgrade"} <= done,
        "scripts/verify.py")
app = read("package")
install = read("install")
langs = read("languages")
engine = read("engine")
gpu = read("offscreen-runs")
viewport = " × ".join(map(str, read("offscreen-1")["viewport"]))
tests = read("tests")
ui = read("visual")
web = read("webkit") if "webkit" in done else None
ordinary_tests = [test for test in tests if test["name"].startswith("mail::tests::")]
peers = read("protocols")
auth_tests = [t for t in tests if t["name"] in {"microsoft_personal_and_enterprise_grants_refresh_rotation_and_logout",
              "google_imap_and_pop_permissions_probe_and_refresh"}]
require(len(auth_tests)==2, "authorization workflow")
require(len(ordinary_tests) >= 24 and peers["status"] == "passed" and peers["bind"] == "127.0.0.1"
        and peers["syntheticAccounts"] == peers["deliveries"] == peers["imapMove"] == 2
        and peers["replyReference"] and peers["richText"] and peers["forwardAttachment"]
        and peers["probeQuit"] >= 6 and peers["tls"] == peers["imapLogin"] + peers["smtpLogin"] + peers["popLogin"]
        and peers["imapFetch"] == peers["popFetch"] == 1 and peers["popDeletes"] == 0
        and peers["imapFlags"] == [r"\Flagged", r"\Seen"] and not peers["plaintextInData"] and not peers["bccInData"]
        and {"mail-gmail", "mail-gmail-password", "mail-folders", "mail-qq", "mail-providers", "mail-outlook", "mail-dark",
             "mail-configured", "mail-sent", "mail-custom", "mail-narrow"} <= set(ui["frames"]), "encrypted ordinary mail")
green = read("greenmail") if "greenmail" in done else None
interop = "未启用额外的 GreenMail 互操作测试。"
if green is not None:
    require(len(green)==2 and all(r["status"]=="passed" and r["bind"]=="127.0.0.1"
            and r["accounts"]==r["smtpDeliveries"]==r["bccDelivered"]==2 and not r["bccHeader"]
            and r["replyReference"] and r["richText"] and r["forwardAttachment"]
            and r["imapFlagged"] and r["imapSeen"] and r["popRetained"] for r in green)
            and {item for r in green for item in r["tls"]} ==
            {"IMAPS","POP3S","SMTP STARTTLS","IMAP STARTTLS","POP3 STLS","SMTPS"}, "GreenMail TLS")
    interop = (f'另以独立的 {green[0]["server"]} 进程运行两轮原生收发，各使用两个测试账号。'
               '六种加密连接均通过，包含 IMAP、POP3、SMTP 的直接 TLS 和显式升级。'
               '另一个客户端独立核对收件箱、已读及星标、POP3 原件、收件人和密送实际收到的内容。未暴露密送头。')
rust_tests = len(tests) - 3 - int(web is not None) - int(green is not None)
web_text = ""
if web:
    require(web["status"] == "passed" and web["remoteResourceAttempts"] == 0
            and not web["persistent"] and not web["contentJavascript"] and not web["unexpectedNavigation"]
            and web["textVisible"] and web["inlineImageDecoded"], "WebKit preview")
    web_text = "另以生产环境的预览代码在隐藏的 WKWebView 内载入合成 HTML 邮件，检查页面保留正文、格式与内嵌图片，禁用网页脚本及持久化存储，未发生意外跳转。本机资源监听器收到 0 次跟踪请求。仅测试进程在独立内容环境执行 DOM 断言。"
trace = read("metal") if "metal" in done else None
models = read("local-models") if "model-list" in done else None
require(app["bytes"] == sum(app["files"].values()) <= 10_000_000, "bundle size")
require(langs["passed"] and langs["rustPercent"] >= 60, "Tokei")
require(install["status"] == "passed" and install["noBuildPaths"] and install["noTestMailbox"] and install["systemOnly"] and install["architecture"] == "arm64", "installation")
require(install["productionOnly"] and install["check"]["instanceLock"] and install["check"]["ignoresTestHome"], "production payload")
startup = read("startup")
require(install["sqlite"] == startup["sqlite"], "bundled SQLite mismatch")
require(startup["status"] == "passed" and startup["simulatedBrowserRoutes"] == ["Google", "Microsoft"], "isolated startup and login")
upgrade = read("upgrade")
require(upgrade["status"] == "passed" and upgrade["to"] == app["version"]
        and upgrade["sha256"] == install["sha256"] and upgrade["isolated"], "packaged upgrade")
require(set(app["files"]) == set(install["files"]), "app files")
require(hashlib.sha256(Path(install["archive"]).read_bytes()).hexdigest() == install["sha256"], "ZIP")
require(ui["status"] == "passed" and tests and all(t["status"] == "passed" for t in tests), "tests")
require(gpu["records"] == 100_000 and gpu["page"] == 50 and gpu["p95_passed"], "GPUI latency")
require(engine["records"] == gpu["records"] and engine["threads"]==33334 and engine["fixture"]=="mixed-v2", "corpus")
require(gpu["new_file"]["first"]["n"]==15, "new file trial")
copies=read("paired-files")
require(copies["copies"]==8 and engine["frequent_terms"]>0 and engine["frequent_bytes"]<=12<<20
        and all(copies[name]["first"]["n"] == 60 and gpu["paired"][name]==copies[name]
                for name in ("base","accelerated")), "independent paired copies")
write("comparison", [{"name":name,"before":round(copies["base"][group][q],3),
                      "after":round(copies["accelerated"][group][q],3),"better":"lower"}
                     for name,group,q in [("首次查询 P50","first","p50"),("首次查询 P95","first","p95"),
                                          ("首次查询 P99","first","p99"),("常规查询 P95","warm","p95"),
                                          ("进程至首屏 P50","startup","p50")]])
require(len(set(read("gpu-varied")["queries"])) == gpu["distinct"]["n"] == 300, "distinct queries")
require(read("gpu-input")["queries"] == read("gpu-varied")["queries"] and gpu["editor"]["n"] == 300, "editor input")
profile = {}
for mode in ["IMAP","POP3"]:
    replay = read("mail-"+mode.lower())
    summary = replay["stats"]
    require(replay["records"] == replay["account"]["uidRows"] == 100000 and replay["page"] == 50
            and replay["account"]["imapMappings"] == (100000 if mode == "IMAP" else 0)
            and replay["protocol"] == [mode,True,True] and replay["queries"] == read("gpu-input")["queries"]
            and summary["n"] == len(replay["samples"]) == 300 and 0 < summary["p95"] <= 30
            and sorted(replay["samples"])[284] == summary["p95"], mode+" profile")
    profile[mode]=summary
system = {
    "date":datetime.now().astimezone().isoformat(timespec="seconds"),
    "machine":command("sysctl","-n","machdep.cpu.brand_string"),
    "os":"macOS " + command("sw_vers","-productVersion"),
    "rust":command("rustc","-V"),
    "xcode":command("xcodebuild","-version").splitlines()[0],
    "architecture":command("uname","-m"),
    "sqlite":startup["sqlite"],
    "sourceDigest":digest([p for folder in ["src","resources",".cargo"] for p in Path(folder).rglob("*") if p.is_file() and p.suffix in (".rs",".m",".sql",".plist",".toml",".txt",".json")] + [Path(p) for p in ["Cargo.lock","Cargo.toml","scripts/icon.swift","scripts/notices.py","scripts/package.sh","scripts/release_flags.py","build.rs","rust-toolchain.toml"]])
}
write("environment",system)
benchmarks = [
    bench("IMAP · 从输入到首屏",profile["IMAP"],"十万封，含文件夹与 UID 映射、建议和绘制"),
    bench("POP3 · 从输入到首屏",profile["POP3"],"十万封，含 UIDL 身份、建议和绘制"),
    bench("首屏 · 常规检索",gpu["warm"],"三次启动，含离屏 Metal 绘制与回读"),
    bench("首屏 · 各条件首次执行",gpu["first"],"每次启动各 15 个条件"),
    bench("首屏 · 不重复查询",gpu["distinct"],"第四次独立启动"),
    bench("输入框 · 不重复查询",gpu["editor"],"从文本替换到建议和首屏绘制完成"),
    bench("新文件 · 首次执行",copies["accelerated"]["first"],"四个独立 APFS 副本，含绘制与回读"),
    bench("仅检索引擎",engine["warm"],"解析到 50 条会话数据"),
]
if trace:
    measure = trace["mailSearch"]
    require(measure["warm"]["n"]==300 and not trace["metal-command-buffer-error"], "Metal trace")
    paired = measure["gpu"]
    require(paired["matched"] == 315 and paired["warm"]["n"] == 300 and paired["first"]["n"] == 15
            and max(measure["warm"]["p95"], paired["warm"]["p95"]) <= 30, "paired GPU completions")
    benchmarks.insert(3, bench("Metal · 查询至 GPU 完成",paired["warm"],"按命令编号与查询逐次匹配"))
    benchmarks.insert(4, bench("Metal · 查询至回读",measure["warm"],"同一批 MailSearch 区间，含回读"))
write("benchmarks",benchmarks)
app_root=Path(install["package"])
tree = "\n".join(f"{size}\t{app_root}/{path}" for path,size in sorted(app["files"].items()))
(REPORTS/"bundle-bytes.txt").write_text(tree+"\n")
(REPORTS/"bundle-du.txt").write_text(command("du","-k","-d","3",str(app_root))+"\n")
write("acceptance",[
    {"name":"签名、体积、解压和单实例启动保护", "status":"passed"},
    {"name":"在临时目录内使用发行 ZIP 替换模拟旧版本", "status":"passed"},
    {"name":"生产源码 Rust 占比", "status":"passed"},
    {"name":"十万封邮件到首屏离屏绘制", "status":"passed"},
    {"name":"Metal System Trace 离屏复核", "status":"passed" if trace else "untested"},
    {"name":"实际屏幕呈现延迟", "status":"untested"},
    {"name":"普通邮箱的双账号、加密收发、中文文件夹移动与本地检索", "status":"passed"},
    {"name":"独立 GreenMail 服务器六种加密连接与密送核验", "status":"passed" if green else "untested"},
    {"name":"旧版 Gmail 数据迁移与账号隔离", "status":"passed"},
    {"name":"模拟 Google 和 Microsoft 授权、真实本机回调及令牌轮换", "status":"passed"},
    {"name":"各服务商真实账号、OAuth 授权及实际钥匙串写入", "status":"untested"},
    {"name":"Gmail 合成响应与离线恢复", "status":"passed"},
    {"name":"真实 Gmail OAuth 与投递", "status":"untested"},
    {"name":"WebKit 隐私和内嵌图片", "status":"passed" if web else "untested"},
    {"name":"本机模型接口与外发限制", "status":"passed"},
    {"name":"纯本地模型的生成质量", "status":"untested"},
])
variant = "本机 ad hoc 签名" if install["adhoc"] else "自定义签名"
sections = [f"""# MailGull {app["version"]} 验收记录

本次记录生成于 {system["date"]}。环境为 {system["machine"]}，{system["os"]}，{system["xcode"]}，{system["rust"]}，内置 SQLite {system["sqlite"]}。部署目标为 macOS {install["minimumOS"]} 和 Apple Silicon。仅在上述机器测量。

## 构建与交付

- Tokei 统计生产源码共 {langs["total"]:,} 行代码，其中 Rust {langs["code"]["Rust"]:,} 行，占 {langs["rustPercent"]:.3f}%。统计范围为 src 下的 Rust、Objective-C 和 SQL，排除单元测试、端到端测试、示例、构建脚本、依赖和生成物。
- 已签名的 MailGull.app 按全部文件逻辑字节数求和，共 {app["bytes"]:,} 字节。上限为 10,000,000 字节。可执行文件、图标、第三方声明、Info.plist 和签名均计入。数据文件、测试数据及外部模型均未随应用分发。
- 发行包是 {install["architecture"]} 单架构，使用{variant}及 Hardened Runtime。已用 codesign 严格核验签名、lipo 核验架构、otool 核验只链接系统库。解压后的可执行文件已检查，不包含构建机器的用户目录、项目目录绝对路径及测试邮箱标记。旧启动参数被拒绝，未创建任何邮箱文件。未做 Apple 公证或其他 Mac 的 Gatekeeper 验收。
- 归档体积为 {install["zipBytes"]:,} 字节。使用 ditto 在独立目录解包，对比所有文件的 SHA-256，复验签名。解压后的发行程序在临时主目录中验证单实例锁，拒绝全部测试参数，忽略开发目录。单封邮件索引、两次查询、字体排版和索引一致性检查由独立测试构建完成。
- 使用本次 ZIP 和校验文件，在回环服务上模拟公开发布，验证从 {upgrade["from"]} 到 {upgrade["to"]} 的匿名下载、跳转、验签和替换。原应用为临时目录内的模拟旧版本，未在本机启动新窗口。
- 应用 ZIP 的 SHA-256 为 {install["sha256"]}。
- 自有生产源码与构建配置的聚合 SHA-256 为 {system["sourceDigest"]}。计算方式见 scripts/evidence.py。

## 测试范围

默认和 UI 测试构建共通过 {rust_tests} 个不同的 Rust 测试。覆盖率门槛的单元测试、macOS 原生接口测试及窗口交互测试均通过。还通过了 rustfmt、默认构建和 UI 测试构建的 Clippy 零警告检查。原生测试从隐藏的 gpui-fast Metal 窗口取得 {len(ui["frames"])} 张画面，涵盖收件箱、会话、分栏、标签、过滤器、撰写、搜索、窄窗口、深色模式、动态表单和 AI 面板。所有数据均为合成邮件。{web_text}

同步测试采用本机模拟 Gmail 响应，覆盖全量及历史同步、游标失效、断点续传、冲突、长时间断网、重复响应、投递结果未知、重试及撤销。对生成的 Gmail 请求体进行 MIME 反解和会话、收件人验证。内容测试覆盖附件副本、移动原文件、异常 EML、损坏或超长的 MBOX 记录、恶意 HTML、AMP 约束、行程和账单更新。搜索测试还覆盖了写入期间的读一致性、缓存失效、高级搜索回填、连续输入更新和键鼠选取会话。模型测试使用只监听回环地址的脚本服务器，覆盖流式及整包响应、来源编号、拒绝重定向、不可用与未确认推理环境。

### 普通邮箱

普通邮箱相关 Rust 测试共 {len(ordinary_tests)} 个。覆盖服务商预设、授权范围及令牌地址、拒绝未受信任的证书、STARTTLS 失败、UIDVALIDITY 变化、CONDSTORE 和 ESEARCH、下载中断、文件夹移动、POP3 重排与无 UIDL 降级、SMTP 部分收件人拒绝、回执丢失和本机写入失败。旧版数据库升级测试核对了 Gmail 邮件、标签、历史游标、草稿及待同步任务。

独立集成测试使用实际授权代码和回环 TCP 回调。模拟浏览器、令牌端点、私有存储与最后的邮件登录，覆盖 Google、个人 Microsoft 和企业 Microsoft 各自的 IMAP 与 POP3 授权。核对 PKCE、state、权限、拒绝授权、无离线令牌、测试不保存、刷新令牌轮换和断开登录。真实的加密邮件登录由单独的协议测试覆盖。

原生窗口在回环地址上连接两个合成账号，完成 {peers["tls"]} 次 TLS 登录和 {peers["deliveries"]} 次 SMTP 回环投递。仅测试登录的 SMTP 连接共 {peers["probeQuit"]} 次。IMAP 已读和星标已回写，一封邮件在收件箱与中文嵌套文件夹之间往返。核对了富文本、回复头、中文附件名和转发后完整字节。两种收信协议各下载正文一次，重复刷新未重复下载，POP3 未删除服务器邮件。测试使用临时证书和仅进程内的模拟钥匙串，在磁盘测试数据中未发现测试密码。断开账号会移除登录凭据并保留缓存。

{interop}

## 检索延迟

数据库为 100,000 封中英文合成邮件，按三封一组建立 33,334 个会话。数据含 40 个自定义标签、投递地址、邮件列表、附件名称、邮件编号和自定义邮件头。首屏请求 50 条会话，交替使用时间和相关性排序。每次调用会解析查询、匹配、排序并聚合会话。索引已建好，重复查询可复用词项和地址位图，结果列表和排序每次重新生成。

首屏计时从提交查询开始，覆盖检索线程、结果交付、GPUI 排版、Metal 离屏绘制与读回。窗口为 {viewport} 像素。首屏按 50 条数据返回，原生虚拟列表仅绘制视口内的行。单独测量了搜索框提交文本替换到建议面板和首屏完成的时间，不包含输入法候选阶段或模型推理。分位数取升序排列后向上取整的秩。

{stats_line("常规首屏",gpu["warm"])}
{stats_line("每个进程内各条件首次执行",gpu["first"])}
{stats_line("独立进程内互不重复的查询",gpu["distinct"])}
{stats_line("从搜索框替换文本开始并绘制搜索建议",gpu["editor"])}
{stats_line("IMAP 账号从搜索框到首屏",profile["IMAP"])}
{stats_line("POP3 账号从搜索框到首屏",profile["POP3"])}
{stats_line("全新数据副本上各条件首次执行",gpu["new_file"]["first"])}
{stats_line("全新数据副本上的后续条件",gpu["new_file"]["warm"])}
{stats_line("仅检索引擎首次执行",engine["first"])}
{stats_line("仅检索引擎重复执行",engine["warm"])}

普通邮箱使用两个不同的 APFS 临时副本，将同一语料转换为协议对应的邮件标识和账号配置。IMAP 另建十万条文件夹及 UID 映射。两个独立进程都按相同顺序输入 300 个不同查询，覆盖建议、匹配、会话排序和绘制。测量时关闭网络同步线程。原始样本见 reports/mail-imap.json 和 reports/mail-pop3.json。

新建三个进程后，进入 main 到收件箱首次离屏绘制完成分别为 {join_ms(gpu["process_to_frame_ms"])} ms。初始化检索与首帧阶段分别为 {join_ms(gpu["initial_frame_ms"])} ms。检索引擎单独打开数据库并加载元数据用时 {engine["load"]:.3f} ms。另起一个进程读取独立文件副本，进入 main 到首屏用时 {gpu["new_file"]["process_to_frame_ms"]:.3f} ms，初始化检索与首帧用时 {gpu["new_file"]["initial_frame_ms"]:.3f} ms。未强制清除系统文件缓存。冷启动不计入常规首屏查询的 30 ms 目标。
"""]
sections.append(f"""### 高频词索引对照

合成库的高频词索引含 {engine["frequent_terms"]} 个词项和相邻短语，匹配位图总计 {engine["frequent_bytes"]:,} 字节，位于邮件库。只通过抽样选出候选词，随后对所有邮件执行完整 FTS5 查询来建立每个词项的位图。更新后的内容和新增邮件继续使用 FTS5，归并和排序在每次查询时完成。

八个进程分别打开新的 APFS 副本。A 组在副本中移除可选索引的有效范围标记，B 组使用正常索引。使用相同可执行程序和语料，按 AB、BA、AB、BA 交替启动。未清除系统缓存。前文的单个独立副本是 B 组最后一次启动。全部样本见 reports/paired-files.json。

{stats_line("A 组仅使用 FTS5 的首次查询",copies["base"]["first"])}
{stats_line("B 组启用高频词索引的首次查询",copies["accelerated"]["first"])}
{stats_line("A 组后续查询",copies["base"]["warm"])}
{stats_line("B 组后续查询",copies["accelerated"]["warm"])}
{stats_line("A 组进入 main 到收件箱",copies["base"]["startup"])}
{stats_line("B 组进入 main 到收件箱",copies["accelerated"]["startup"])}
""")
if "mail-writes" in done:
    wal_rows = []
    wal_text = []
    for mode in ("IMAP","POP3"):
        data = read("wal-" + mode.lower())
        writer = data["writer"]
        commits = len(writer["commitsMs"])
        times = data["stats"]
        require(commits >= 6 and not writer["transport"] and writer["field"] == "UNREAD"
                and writer["batch"] == 8 and writer["intervalMs"] == 160
                and data["queries"] == read("gpu-input")["queries"]
                and data["account"]["uidRows"] == data["records"] == 100000
                and data["account"]["imapMappings"] == (100000 if mode == "IMAP" else 0)
                and data["protocol"] == [mode,True,True] and len(data["samples"]) == times["n"] == 300
                and sorted(data["samples"])[284] == times["p95"], mode+" concurrent flag writes")
        name = mode+" · 同时更新本地标志"
        note = f'{commits} 批事务，共更新 {commits*writer["batch"]} 封邮件的已读状态'
        wal_rows.append(bench(name, times, note))
        wal_text.append(stats_line(f"{name}，{note}，查询", times))
    write("wal-benchmarks",wal_rows)
    sections.append("""### 普通邮箱并发写入补测

另外为两个账号各创建一份十万封邮件的独立副本，复用相同的 300 个输入条件。写入连接每次等待 160 毫秒，然后在一个事务中切换 8 封合成邮件的已读状态，更新标签及标志位。应用通过实际的索引变更队列刷新。每轮结束后核对全部标签与已读位是否一致，并运行 SQLite 快速检查。该测试只模拟本机数据库写入，不包括网络同步或下载。原始记录见 reports/wal-imap.json 和 reports/wal-pop3.json。补测独立统计。

"""+"\n".join(wal_text)+"\n")
if trace:
    sections.append(f"""### Instruments 复核

另启一次进程，使用 Metal System Trace 和 Points of Interest 抓取，按进程及 MailSearch 区间筛选。帧分配表记录 {paired["frame_assignments"]} 条本进程的命令缓冲区记录，含启动帧。独立提交表有 {trace["metal-application-command-buffer-submissions"]} 条记录，其中 {paired["matched_submissions"]} 条编号和创建时间与帧分配表一致。提交表中缺少 {paired["missing_submission_rows"]} 条帧记录。GPU 命令错误 {trace["metal-command-buffer-error"]} 次。

逐次匹配 {paired["matched"]} 个查询区间，每个区间仅有一次本进程的缓冲区创建记录。同时核对帧序号与查询编号、创建和提交顺序，再按缓冲区编号匹配 Metal 完成事件，从搜索开始计时。完成事件晚于回读结束的有 {paired["completed_after_readback"]} 次。计入回读的时间取自同一次查询的 MailSearch 结束事件。

{stats_line("首轮查询开始到 GPU 命令完成",paired["first"])}
{stats_line("后续查询开始到 GPU 命令完成",paired["warm"])}
{stats_line("首轮查询开始到离屏回读",measure["first"])}
{stats_line("后续查询开始到离屏回读",measure["warm"])}

摘要在 reports/metal.json。原始轨迹仅保留在本机 target 目录，不进入分发包。
""")
if (REPORTS / "before-prefetch.json").is_file():
    previous = read("before-prefetch")
    sections.append(f"""### 首次读取会话摘要

当前应用在加载索引时并行预读最近邮件的标志列。单独的只读连接每行检查时间预算与取消状态，最多访问 16,384 条。打开小于 16 MiB 的数据库时跳过。预读不影响匹配和排序，系统文件页缓存可能随着内存压力被回收。

预读前的版本在 {previous["environment"]["date"]} 使用相同语料、页长和查询组。从四份新建的 APFS 副本分别启动，每次运行 15 个首次条件，启用高频词索引。它与本次运行发生在不同时间，未控制系统负载，不据此推断所有环境的速度提升。原始记录和生产源码指纹见 reports/before-prefetch.json。

{stats_line("预读前，首次执行",previous["accelerated"]["first"])}
{stats_line("当前版本，首次执行",copies["accelerated"]["first"])}
{stats_line("预读前，进入 main 到收件箱首屏",previous["accelerated"]["startup"])}
{stats_line("当前版本，进入 main 到收件箱首屏",copies["accelerated"]["startup"])}
""")
if (REPORTS / "observed-load.json").is_file():
    extra = read("observed-load")
    if extra["measurements"]["records"]==gpu["records"] and extra["measurements"]["page"]==gpu["page"]:
        observed = extra["measurements"]
        sections.append(f"""### 高负载期间的补充观测

{extra["date"]} 留存的独立样本来自加入高频词索引之前的早期构建，使用同一份测试语料。该次测试在发行包编译路径映射调整前执行，机器同时存在其他负载，未控制负载种类或强度。以下为应用内计时。该轮随后执行的 Instruments 记录未完整取得轨迹，未用于 Metal 验收。保留本轮数据，便于判断首次输入延迟和长尾风险。

{stats_line("高负载时各条件首次执行",observed["first"])}
{stats_line("高负载时常规首屏",observed["warm"])}
{stats_line("高负载时不重复查询",observed["distinct"])}
{stats_line("高负载时从输入框开始",observed["editor"])}
{stats_line("高负载时新数据副本首次执行",observed["new_file"]["first"])}

这次观测中首次执行条件的 P95 超过 30 ms。其结果只作为优化前的记录。全部样本和早期源码指纹见 reports/observed-load.json。
""")
sections.append("""### 验收边界

离屏首屏检索的 P95 在 30 ms 以内。没有测量合成器将应用表面呈现在实体显示器上的时间，屏幕呈现指标仍待验证。不能把本组样本推广为所有硬件、所有邮箱和任意布尔表达式的上限。原始逐次样本见 reports/offscreen-*.json 、reports/gpu-varied.json、reports/gpu-input.json 和 reports/new-file.json。

## 仍需真实环境的项目

未登录商业邮箱，未收发、上传或修改任何用户邮件。各服务商的线上收发、Google 和 Microsoft 的浏览器登录及令牌轮换、企业授权策略、邮箱配额、系统钥匙串授权、跨设备同步和桌面通知仍待真实环境联调。模型的回答准确度和翻译质量需用已确认纯本地运行的具体模型验收。远程 AMP 表单提交和联网刷新保持禁用。
""")
if models:
    require(not models["inference_requested"] and not models["email_content_sent"], "Magpie check")
    sections.append(f'本机 Magpie 的模型列表接口返回 {models["count"]} 个模型。只请求了列表，未发起推理，也没有发出邮件内容。\n')
sections.append("复验方法见 docs/DEVELOPMENT.md。每个步骤的命令和退出状态记录在 reports/verification.json。\n")
(ROOT/"docs/VALIDATION.md").write_text("\n".join(sections))
print(f'{rust_tests} Rust tests, {len(ui["frames"])} frames, {app["bytes"]} bytes, P95 {gpu["warm"]["p95"]:.3f} ms.')
