"""The coverage gate must reject partial, malformed and rounded-up reports."""
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import coverage_report as coverage


class RustResults(unittest.TestCase):
    summary = "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.1s\n"

    def test_serial_native_diagnostics_and_parallel_results_agree(self):
        parallel = "test sign ... ok\ntest pdf ... ok\n"
        serial = "test sign ... replacing existing signature\nditto: missing.app\nok\ntest pdf ... PDF diagnostic\nok\n"
        for log in (serial, parallel):
            self.assertEqual(coverage.rust_test_names(log + self.summary), ["sign", "pdf"])

    def test_reject_incomplete_ignored_failed_or_filtered_suites(self):
        cases = "test sign ... ok\ntest pdf ... ok\n"
        for log in ("", cases, self.summary, cases + self.summary + "test next ... ",
                    cases.replace("sign ... ok", "sign ... FAILED") + self.summary,
                    cases.replace("pdf ... ok", "pdf ... ignored") + self.summary,
                    cases + self.summary.replace("2 passed", "1 passed"),
                    cases + self.summary.replace("0 ignored", "1 ignored"),
                    cases + self.summary.replace("0 filtered", "1 filtered"),
                    cases + self.summary.replace("ok.", "FAILED.")):
            with self.subTest(log=log), self.assertRaises(ValueError):
                coverage.rust_test_names(log)


class CoverageGate(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        src = self.root / "src"
        src.mkdir()
        (src / "lib.rs").write_text("pub mod inbox;\n")
        (src / "inbox.rs").write_text("fn a() {}\n#[cfg(test)]\nmod tests {\n    fn large_test() {}\n}\nfn b() {}\n")
        (src / "mac.m").write_text("void first(void) {}\nvoid second(void) {}\n")
        self.rust = self.root / "rust.info"
        self.rust.write_text("SF:src/inbox.rs\nDA:1,0\nDA:4,30\nDA:6,4\nend_of_record\n")
        self.mac = self.root / "mac.info"
        self.mac.write_text(f"SF:{src}/mac.m\nDA:1,1\nDA:2,0\nend_of_record\n")

    def test_merge_aliases_and_ignore_only_tests(self):
        other = self.root / "alias.info"
        other.write_text("SF:tests/../src/inbox.rs\nDA:1,2\nDA:6,1\nend_of_record\n"
                         "SF:tests/inbox.rs\nDA:1,1\nend_of_record\n")
        files = coverage.collect([self.mac, self.rust, other], self.root)
        self.assertEqual(files, {"src/inbox.rs": {1: 2, 6: 5}, "src/mac.m": {1: 1, 2: 0}})
        with redirect_stdout(StringIO()):
            summary = coverage.write_report(files, self.root / "result")
        self.assertEqual(summary["total"], {"total": 4, "covered": 3, "pct": 75.0})
        self.assertEqual(json.loads((self.root / "result/lines.json").read_text()), summary)
        self.assertEqual(coverage.collect([self.root / "result/lcov.info"], self.root), files)

    def test_conditional_helpers_are_not_counted_as_shipping_lines(self):
        source = """#[cfg(test)]
pub(crate) fn local_server() {
    listen();
}
fn app() {
    #[cfg(feature = "ui-tests")]
    if testing {
        if available {
            exercise();
        }
    }
    send();
}"""
        self.assertEqual(coverage.test_lines(source), {1, 2, 3, 4, 6, 7, 8, 9, 10, 11})
        self.assertEqual(coverage.test_lines("""fn shipping() {
    if testing {
    }
}"""), set())
        with self.assertRaises(ValueError):
            coverage.test_lines("""#[cfg(test)]
mod tests {
    fn t() {}""")

    def test_reject_missing_sources_and_out_of_bounds_lines(self):
        with self.assertRaisesRegex(ValueError, "mac.m"):
            coverage.collect([self.rust], self.root)
        for record in ["DA:0,1", "DA:3,1", "DA:1,-1", "DA:1,invalid"]:
            with self.subTest(record=record), self.assertRaises(ValueError):
                self.mac.write_text(f"SF:src/mac.m\n{record}\nend_of_record\n")
                coverage.collect([self.mac, self.rust], self.root)

    def test_module_declarations_do_not_exempt_executable_lib_code(self):
        (self.root / "src/lib.rs").write_text("pub mod inbox;\npub fn run() {}\n")
        with self.assertRaisesRegex(ValueError, "lib.rs"):
            coverage.collect([self.mac, self.rust], self.root)

    def test_thresholds_use_exact_ratios_and_require_each_critical_file(self):
        summary = {key: {"total": 100, "covered": 95} for key in coverage.CRITICAL}
        summary["total"] = {"total": 100, "covered": 98}
        report = self.root / "summary.md"
        coverage.enforce(summary, report)
        self.assertEqual(report.read_text().count("通过"), len(coverage.CRITICAL) + 1)
        with self.assertRaisesRegex(SystemExit, "total"):
            coverage.enforce({**summary, "total": {"total": 100, "covered": 97}}, report)
        self.assertIn("97 / 100 | 97.0000% | 98% | 失败", report.read_text())
        for ratio in [(0, 0), (101, 100), (9_799_999, 10_000_000)]:
            with self.assertRaisesRegex(SystemExit, "total"):
                coverage.enforce({**summary, "total": {"covered": ratio[0], "total": ratio[1], "pct": 98.0}})
        for key in coverage.CRITICAL:
            without = summary.copy()
            del without[key]
            with self.subTest(key=key), self.assertRaisesRegex(SystemExit, key):
                coverage.enforce(without)
            with self.assertRaisesRegex(SystemExit, key):
                coverage.enforce({**summary, key: {"total": 100, "covered": 94}})
