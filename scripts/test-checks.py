#!/usr/bin/env python3
"""Tests of the check scripts: each must refuse the bad input it exists for.

Run from the repository root: python scripts/test-checks.py
"""
import contextlib
import importlib.util
import io
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).parent


def load(name: str):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), SCRIPTS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


tags = load("check-comment-tags")
index = load("check-decision-index")
deps = load("check-core-deps")
notices = load("check-notices")
coverage = load("check-example-coverage")
loom = load("run-loom")
miri = load("run-miri")
shape = load("check-shape-append-only")
arm = load("check-arm-modules")

RECORD = """\
| Q99 | something |
| Q100 | something later |
### Q1. A rule
"""


class ArmModules(unittest.TestCase):
    def test_arm_modules_that_an_x64_pc_refuses_pass(self):
        loads = {"arm64-win": "193", "arm64x-win": "193", "x86_64-win": "0"}
        self.assertEqual(arm.problems(loads), [])

    def test_an_arm_module_that_loads_or_crashes_or_fails_otherwise_is_found(self):
        for printed, named in (("0", "loaded"), ("", "crashed"), ("126", "error 126")):
            found = arm.problems({"arm64ec-win": printed, "x86_64-win": "0"})
            self.assertEqual(len(found), 1, printed)
            self.assertIn("arm64ec-win", found[0])
            self.assertIn(named, found[0])

    def test_an_x64_module_that_does_not_load_is_found(self):
        found = arm.problems({"arm64-win": "193", "x86_64-win": "193"})
        self.assertEqual(len(found), 1)
        self.assertIn("x86_64-win", found[0])

    def test_a_bundle_without_both_kinds_of_module_fails(self):
        self.assertEqual(arm.problems({"x86_64-win": "0"}), ["no Arm module"])
        self.assertEqual(arm.problems({"arm64-win": "193"}), ["no module in x86_64-win"])


class CommentTags(unittest.TestCase):
    def ids(self):
        return tags.record_ids(RECORD)

    def test_ids_of_any_width_are_read(self):
        defined, _, _ = self.ids()
        self.assertIn("Q100", defined)
        self.assertIn("Q99", defined)

    def test_an_id_past_99_in_a_comment_is_found(self):
        hits = tags.problems_in("// see Q100", False, self.ids())
        self.assertEqual(hits, ["Q100"])

    def test_a_record_without_ids_fails(self):
        with self.assertRaises(tags.CheckError):
            tags.record_ids("| id | text |\n| --- | --- |\n")

    def test_a_quote_char_literal_does_not_hide_a_comment(self):
        found = tags.slash_comments("let q = '\"'; // Q100 here\n")
        self.assertEqual(len(found), 1)
        self.assertIn("Q100", found[0][1])

    def test_a_string_with_an_escaped_backslash_ends(self):
        found = tags.slash_comments('let p = "\\\\"; // after\n')
        self.assertEqual(len(found), 1)

    def js(self, source: str):
        return tags.comments("page/src/sample.ts", source)

    def test_a_single_quoted_string_with_a_double_quote_hides_no_comment(self):
        self.assertEqual(self.js("const q = 'a\"b'; // Q100 here\n"), [(1, "// Q100 here")])
        self.assertEqual(self.js("const q = 'it\\'s \"'; // Q100\n"), [(1, "// Q100")])

    def test_a_template_literal_hides_its_text_and_no_comment_after_it(self):
        self.assertEqual(self.js("const t = `a\"b`; // Q100\n"), [(1, "// Q100")])
        self.assertEqual(self.js("const u = `http://x`; // Q100\n"), [(1, "// Q100")])

    def test_a_template_literal_over_two_lines_ends_where_it_closes(self):
        source = "const t = `a\n// not a comment \"\n`; // Q100\n"
        self.assertEqual(self.js(source), [(3, "// Q100")])

    def test_a_template_expression_is_code_whose_braces_and_strings_count(self):
        self.assertEqual(self.js("const t = `${'\"'}`; // Q100\n"), [(1, "// Q100")])
        self.assertEqual(self.js("const t = `${ {a: '`'}.a } \"`; // Q100\n"), [(1, "// Q100")])
        # The object's brace closes the object, not the expression.
        self.assertEqual(self.js("const t = `${ {a: 1}['`'] }` + x; // Q100\n"), [(1, "// Q100")])
        self.assertEqual(self.js("const t = `${f(/* Q99 */ 1)}`;\n"), [(1, "/* Q99 */")])

    def test_a_cpp_raw_string_hides_quotes_and_slashes_across_lines(self):
        cpp = lambda source: tags.comments("adapters/juce/sample.cpp", source)
        self.assertEqual(cpp('auto s = R"x(a "b)x"; // Q100\n'), [(1, "// Q100")])
        self.assertEqual(cpp('auto s = u8R"(\n// not a comment\n)"; // Q100\n'), [(3, "// Q100")])
        self.assertEqual(cpp('auto n = 1\'000; // Q100\n'), [(1, "// Q100")], "a digit separator")
        self.assertEqual(cpp('auto q = \'\\\'\'; // Q100\n'), [(1, "// Q100")], "an escaped quote")

    def test_a_block_comment_over_lines_is_read_on_each(self):
        self.assertEqual(tags.slash_comments("a; /* one\ntwo */ b; // three\n"), [(1, "/* one"), (2, "two */ // three")])

    def rust(self, source: str):
        """Writes `source` to a file and returns the facts `cargo xtask scan` reads from it."""
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "sample.rs"
            path.write_text(source, encoding="utf-8")
            return tags.xtask_facts("scan", [str(path)])[str(path)]

    def test_a_rust_comment_citing_an_id_is_refused(self):
        facts = self.rust("fn a() {}\n// see Q100\n/// and Q99\n")
        found = tags.rust_comments(facts)
        self.assertEqual([n for n, _ in found], [2, 3])
        self.assertEqual([tags.problems_in(c, False, self.ids()) for _, c in found], [["Q100"], ["Q99"]])

    def test_a_comment_after_a_string_over_two_lines_is_read(self):
        found = tags.rust_comments(self.rust('let s = "abc\ndef"; // Q100\n'))
        self.assertEqual(found, [(2, "// Q100")])

    def test_a_raw_string_and_a_char_literal_hide_no_comment(self):
        found = tags.rust_comments(self.rust('let a = br#"say "hi"#; let q = \'"\'; // D6\n'))
        self.assertEqual(found, [(1, "// D6")])

    def test_rust_string_literals_and_names_are_read(self):
        defined = self.ids()[0]
        source = 'fn each_origin_falls_back_as_q99_lists() {\n    assert!(x, "snapped (Q100)");\n    let k = "Q99";\n}\n'
        hits = [
            (line, tags.literal_problems(text, defined, is_name))
            for line, text, is_name in tags.rust_literals(self.rust(source))
        ]
        self.assertEqual(hits, [(1, ["q99"]), (2, ["Q100"]), (3, [])])

    def test_a_literal_in_a_comment_is_not_read(self):
        self.assertEqual(tags.rust_literals(self.rust('// "Q100"\nlet a = 1;\n')), [])

    def test_a_tab_and_a_backslash_in_a_literal_survive_the_round_trip(self):
        found = tags.rust_literals(self.rust(r'let a = "x\ty\\z";' + chr(10)))
        self.assertEqual([text for _, text, _ in found], ["x" + chr(9) + "y" + chr(92) + "z"])

    def test_rust_that_does_not_lex_fails(self):
        with self.assertRaises(tags.CheckError):
            self.rust('let s = "never closed;\n')

    def test_no_rust_file_to_scan_is_no_facts(self):
        self.assertEqual(tags.xtask_facts("scan", []), {})

    def test_a_scanned_file_that_is_not_utf8_fails_and_a_corpus_entry_is_not_scanned(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "notes.md"
            path.write_bytes(b"caf\xe9\n")
            with self.assertRaises(tags.CheckError):
                tags.read_scanned(str(path))
            path.write_text("fine\n", encoding="utf-8")
            self.assertEqual(tags.read_scanned(str(path)), "fine\n")
        self.assertTrue(tags.is_scanned("crates/x/src/lib.rs"))
        self.assertTrue(tags.is_scanned("adapters/juce/CMakeLists.txt"))
        self.assertFalse(tags.is_scanned("fuzz/corpus/ump_packets/mixed"))

    def test_a_check_that_cannot_run_fails_with_its_reason_not_an_exit_deep_inside(self):
        def cannot_run():
            raise tags.CheckError("cannot run")

        was, tags.check = tags.check, cannot_run
        try:
            with contextlib.redirect_stderr(io.StringIO()) as err:
                status = tags.main()
        finally:
            tags.check = was
        self.assertEqual(status, 1)
        self.assertIn("cannot run", err.getvalue())

    def test_the_decision_history_is_exempt_like_the_record_and_its_index(self):
        source = (SCRIPTS / "check-comment-tags.py").read_text(encoding="utf-8")
        self.assertIn('HISTORY = "docs/decision-history.md"', source)
        self.assertEqual(tags.HISTORY, "docs/decision-history.md")


    def test_the_generated_files_are_read_from_their_generator(self):
        generated = tags.generated_files()
        self.assertIn("page/src/generated/protocol.ts", generated)
        self.assertIn("page/test/generated/params.ts", generated)

    def test_a_generator_that_yields_no_generated_file_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "generate.rs"
            path.write_text("pub fn generated() -> Vec<Generated> {" + chr(10) + "    Vec::new()" + chr(10) + "}" + chr(10), encoding="utf-8")
            with self.assertRaises(tags.CheckError):
                tags.generated_files(str(path))

    def test_shell_comments_are_read(self):
        found = tags.comments("scripts/x.sh", "echo hi # Q100\n")
        self.assertEqual(len(found), 1)

    def test_an_apostrophe_in_a_yaml_plain_scalar_hides_no_comment(self):
        found = tags.comments("ci.yml", "- name: the scripts' tests # Q100\n")
        self.assertEqual(len(found), 1)
        self.assertIn("Q100", found[0][1])

    def test_a_quoted_yaml_value_still_hides_a_hash(self):
        self.assertEqual(tags.comments("ci.yml", "- name: 'a # b'\n"), [])
        self.assertEqual(tags.comments("ci.yml", 'key: "a # b" # real\n')[0][1], "# real")

class DecisionIndex(unittest.TestCase):
    def defined(self, source: str, name: str) -> bool:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "sample.rs"
            path.write_text(source, encoding="utf-8")
            index.definitions.cache_clear()
            return index.found_in(str(path), source, name)

    def test_a_use_list_does_not_define_a_field_or_variant(self):
        source = "use hapto::{\n    Commit, ParamId,\n};\nfn f() {}\n"
        self.assertFalse(self.defined(source, "ParamId"))
        self.assertTrue(self.defined(source, "f"))

    def test_a_path_needs_every_name_defined(self):
        source = "struct A;\nimpl A { fn go(&self) {} }\n"
        self.assertTrue(self.defined(source, "A::go"))
        self.assertFalse(self.defined(source, "A::stop"))
        self.assertFalse(self.defined(source, "B::go"))

    def test_a_keyword_and_name_in_a_comment_or_string_define_nothing(self):
        source = '// the fn tick runs here\nconst S: &str = "struct Gain { depth: u8 }";\nfn other() {}\n'
        for name in ("tick", "Gain", "depth"):
            self.assertFalse(self.defined(source, name), name)

    def test_a_non_rust_item_must_appear_as_written(self):
        self.assertTrue(index.found_in("ci.yml", "jobs:\n  core-alone:\n", "core-alone"))
        self.assertFalse(index.found_in("ci.yml", "jobs:\n  other:\n", "core-alone"))

    def test_an_index_with_no_heading_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            empty = Path(directory) / "decision-index.md"
            empty.write_text("# Index\n\nnothing listed\n", encoding="utf-8")
            was, index.INDEX = index.INDEX, empty
            try:
                with contextlib.redirect_stdout(io.StringIO()) as out:
                    status = index.main()
            finally:
                index.INDEX = was
        self.assertEqual(status, 1)
        self.assertIn("no heading found", out.getvalue())


class CoreDeps(unittest.TestCase):
    def package(self, name, path, depends=()):
        return {
            "name": name,
            "manifest_path": str(Path("/repo") / path / "Cargo.toml"),
            "dependencies": [{"name": d, "kind": None} for d in depends],
        }

    def test_a_new_plugin_under_examples_takes_the_plugin_layer(self):
        packages = [
            self.package("hapto-host", "crates/host"),
            self.package("hapto-example-reverb", "examples/reverb", ["hapto-host"]),
        ]
        problems = deps.layering_problems(
            [p for p in packages] + [self.package(n, f"crates/{n}") for n in deps.LAYERS if n != "hapto-host"],
            Path("/repo"),
        )
        self.assertEqual([p for p in problems if "reverb" in p], [])

    def test_a_crate_outside_examples_still_needs_a_layer(self):
        packages = [self.package("hapto-new", "crates/new")]
        problems = deps.layering_problems(packages, Path("/repo"))
        self.assertIn("hapto-new has no layer in LAYERS", problems)

    def test_a_table_entry_that_is_no_crate_fails(self):
        problems = deps.layering_problems([], Path("/repo"))
        self.assertIn("hapto-host is in LAYERS but is not a workspace crate", problems)

    def test_common_ui_stacks_are_forbidden(self):
        for name in ["egui", "eframe", "iced", "iced_wgpu", "slint", "sdl2", "glfw", "x11", "x11rb",
                     "wayland-client"]:
            self.assertTrue(deps.forbidden(name), name)
        self.assertFalse(deps.forbidden("serde"))


class Notices(unittest.TestCase):
    ENTRY_RULE = "-" * 79
    PART_RULE = "=" * 79
    MIT = "MIT"
    CHOICE = "MIT OR Apache-2.0"
    TOKIO = "tokio (Tokio Contributors), version 1.54.1"
    GTK = "The gtk-rs bindings (the gtk-rs project)"

    def entry(self, title: str, text: str = "Text.") -> str:
        return f"{self.ENTRY_RULE}\n{title}\n{self.ENTRY_RULE}\n\n{text}\n\n"

    def text(self, plugin: str = "", app_linux: str = "", app_macos: str = "") -> str:
        """A file with every part, the plugin's and the apps' on Linux and macOS
        as given."""
        bodies = {notices.APP: "", notices.APP_LINUX: app_linux, notices.APP_PIPEWIRE: "",
                  notices.APP_MACOS: app_macos}
        out = "Third-party notices\n\n" + plugin
        for title, body in bodies.items():
            out += f"{self.PART_RULE}\n{title}\n{self.PART_RULE}\n\n{body}"
        return out

    def trees(self, plugin=(), app_linux=(), app_macos=()):
        """Every build carries `plugin`, the apps on Linux `app_linux` too, and
        the app on macOS `app_macos`."""
        trees = {}
        for label, covering, _, _ in notices.BUILDS:
            trees[label] = {("libc", "0.2.191", self.CHOICE), *plugin}
            if notices.APP_LINUX in covering:
                trees[label] |= set(app_linux)
            if notices.APP_MACOS in covering:
                trees[label] |= set(app_macos)
        return trees

    def test_a_crate_with_one_licence_that_no_part_names_fails(self):
        found = notices.problems(
            self.text(plugin=self.entry(self.TOKIO)),
            self.trees(plugin=[("tokio", "1.54.1", self.MIT), ("ts-rs", "12.0.1", self.MIT)]),
        )
        self.assertEqual(len(found), 1)
        self.assertIn("ts-rs 12.0.1", found[0])

    def test_a_crate_offered_under_a_choice_needs_no_entry(self):
        found = notices.problems(
            self.text(plugin=self.entry(self.TOKIO)),
            self.trees(plugin=[("tokio", "1.54.1", self.MIT), ("serde", "1.0.230", self.CHOICE)]),
        )
        self.assertEqual(found, [])

    def test_a_crate_that_names_no_licence_needs_an_entry(self):
        found = notices.problems(
            self.text(plugin=self.entry(self.TOKIO)),
            self.trees(plugin=[("tokio", "1.54.1", self.MIT), ("unnamed", "1.0.0", "")]),
        )
        self.assertEqual(len(found), 1)
        self.assertIn("unnamed 1.0.0 (no licence named)", found[0])

    def test_a_licence_offers_a_choice_only_through_an_or_outside_brackets(self):
        for licence in ["MIT OR Apache-2.0", "MIT/Apache-2.0", "(MIT OR Apache-2.0)",
                        "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT"]:
            self.assertFalse(notices.no_choice(licence), licence)
        for licence in ["MIT", "Apache-2.0 AND MIT", "(MIT OR Apache-2.0) AND Unicode-3.0", ""]:
            self.assertTrue(notices.no_choice(licence), licence)
        found = notices.problems(
            self.text(plugin=self.entry(self.TOKIO)),
            self.trees(plugin=[("tokio", "1.54.1", self.MIT),
                               ("unicode-ident", "1.0.24", "(MIT OR Apache-2.0) AND Unicode-3.0")]),
        )
        self.assertEqual(len(found), 1)
        self.assertIn("unicode-ident 1.0.24", found[0])

    def test_a_crate_in_backticks_in_another_crate_s_entry_is_not_named(self):
        text = self.text(plugin=self.entry(self.TOKIO, "Through `slab` and `slab` 0.4.12."))
        found = notices.problems(
            text, self.trees(plugin=[("tokio", "1.54.1", self.MIT), ("slab", "0.4.12", self.MIT)]),
        )
        self.assertEqual(len(found), 1)
        self.assertIn("slab 0.4.12", found[0])

    def test_a_work_names_the_crates_that_its_text_gives_with_a_version(self):
        text = "Through `wry`, it carries `glib` 0.18.5 and\n`gtk` 0.18.2, but not `atk`."
        self.assertEqual(notices.entry_crates(self.GTK, text), [("glib", "0.18.5"), ("gtk", "0.18.2")])
        found = notices.problems(
            self.text(plugin=self.entry(self.GTK, text)),
            self.trees(plugin=[("glib", "0.18.5", self.MIT), ("gtk", "0.18.2", self.MIT),
                               ("atk", "0.18.2", self.MIT)]),
        )
        self.assertEqual(len(found), 1)
        self.assertIn("atk 0.18.2", found[0])

    def test_each_version_of_a_named_crate_needs_naming(self):
        foundation = "objc2-core-foundation (Mads Marquart), version 0.3.2"
        text = self.text(plugin=self.entry(self.TOKIO) + self.entry(foundation))
        found = notices.problems(text, self.trees(plugin=[
            ("tokio", "1.54.1", self.MIT),
            ("tokio", "0.2.25", self.MIT),
            ("objc2-core-foundation", "0.3.2", "Zlib OR Apache-2.0 OR MIT"),
            ("objc2-core-foundation", "0.2.2", "Zlib OR Apache-2.0 OR MIT"),
        ]))
        self.assertEqual(len(found), 2)
        self.assertIn("objc2-core-foundation 0.2.2", found[0])
        self.assertIn("tokio 0.2.25", found[1])

    def test_a_crate_that_the_app_s_part_names_must_be_named_for_a_plugin_that_carries_it(self):
        foundation = ("objc2-core-foundation", "0.3.2", "Zlib OR Apache-2.0 OR MIT")
        text = self.text(
            plugin=self.entry(self.TOKIO),
            app_macos=self.entry("objc2-core-foundation (Mads Marquart), version 0.3.2"),
        )
        tokio = ("tokio", "1.54.1", self.MIT)
        self.assertEqual(notices.problems(text, self.trees(plugin=[tokio], app_macos=[foundation])), [])
        found = notices.problems(text, self.trees(plugin=[tokio, foundation]))
        self.assertEqual(len(found), 1)
        self.assertIn("objc2-core-foundation 0.3.2", found[0])

    def test_a_title_at_a_version_that_no_build_carries_fails(self):
        found = notices.problems(
            self.text(plugin=self.entry(self.TOKIO)),
            self.trees(plugin=[("tokio", "1.55.0", self.MIT)]),
        )
        self.assertEqual(found[-1], "the plugin's part names tokio 1.54.1, which no build that it covers carries")

    def test_a_version_that_only_builds_outside_the_part_carry_fails(self):
        objc2 = ("objc2", "0.5.3", self.MIT)
        tokio = ("tokio", "1.54.1", self.MIT)
        text = self.text(plugin=self.entry(self.TOKIO),
                         app_linux=self.entry("objc2 (Steven Sheldon), version 0.5.3"))
        self.assertEqual(notices.problems(text, self.trees(plugin=[tokio], app_linux=[objc2])), [])
        found = notices.problems(text, self.trees(plugin=[tokio], app_macos=[objc2]))
        self.assertIn(
            "the part 'A standalone app on Linux' names objc2 0.5.3, which no build that it covers carries", found,
        )

    def test_a_title_pairs_its_crates_with_their_versions(self):
        title = "objc2, objc-sys and block2 (Steven Sheldon, Mads Marquart), versions 0.5.3, 0.3.5 and 0.5.1"
        self.assertEqual(notices.entry_crates(title, ""),
                         [("objc2", "0.5.3"), ("objc-sys", "0.3.5"), ("block2", "0.5.1")])
        title = "pipewire and libspa (the pipewire-rs project), version 0.10.1"
        self.assertEqual(notices.entry_crates(title, ""), [("pipewire", "0.10.1"), ("libspa", "0.10.1")])
        title = "wasi (the 2.0.0 team), version 0.11.1+wasi-snapshot-preview1"
        self.assertEqual(notices.entry_crates(title, ""), [("wasi", "0.11.1+wasi-snapshot-preview1")])
        self.assertEqual(notices.entry_crates(self.GTK, "With `zerovec` 0.11.9. And `yoke` 0.8.0-rc.1."),
                         [("zerovec", "0.11.9"), ("yoke", "0.8.0-rc.1")])
        self.assertEqual(notices.entry_crates("VST 3 SDK (Steinberg Media Technologies GmbH), version 3.8.1", ""),
                         [])
        with self.assertRaises(notices.CheckError):
            notices.entry_crates("tokio and slab (Tokio Contributors), versions 1.54.1, 0.4.12 and 1.0.0", "")

    def test_a_title_that_names_neither_crates_nor_a_known_work_fails(self):
        for title in ["Tokio (Tokio Contributors), version 1.54.1",
                      "tracing, and tracing-core (Tokio Contributors), versions 0.1.44 and 0.1.36",
                      "objc2-web-kit & objc2-exception-helper (Mads Marquart), version 0.3.2"]:
            with self.assertRaises(notices.CheckError, msg=title):
                notices.entry_crates(title, "")

    def test_a_title_with_no_author_fails(self):
        text = self.text(plugin=self.entry(self.TOKIO) + self.entry("slab, version 0.4.12"))
        with self.assertRaises(notices.CheckError) as raised:
            notices.problems(text, self.trees(plugin=[("tokio", "1.54.1", self.MIT)]))
        self.assertIn("names no author", str(raised.exception))

    def test_a_part_that_appears_twice_fails(self):
        text = self.text(plugin=self.entry(self.TOKIO))
        text += f"{self.PART_RULE}\n{notices.APP_LINUX}\n{self.PART_RULE}\n\n"
        with self.assertRaises(notices.CheckError):
            notices.problems(text, self.trees(plugin=[("tokio", "1.54.1", self.MIT)]))

    def test_a_file_that_names_no_crate_fails(self):
        with self.assertRaises(notices.CheckError):
            notices.problems(self.text(), self.trees())

    def test_a_missing_part_fails(self):
        text = self.text(plugin=self.entry(self.TOKIO)).replace(notices.APP_MACOS, "Another title")
        with self.assertRaises(notices.CheckError):
            notices.problems(text, self.trees(plugin=[("tokio", "1.54.1", self.MIT)]))

    def test_a_build_that_cargo_lists_nothing_for_fails(self):
        trees = self.trees(plugin=[("tokio", "1.54.1", self.MIT)])
        trees[notices.BUILDS[0][0]] = set()
        with self.assertRaises(notices.CheckError):
            notices.problems(self.text(plugin=self.entry(self.TOKIO)), trees)

    def tree_with(self, run):
        """Calls `tree` for two targets with `subprocess.run` replaced by `run`."""
        was, notices.subprocess.run = notices.subprocess.run, run
        try:
            return notices.tree(["x86_64-pc-windows-msvc", "aarch64-apple-darwin"], ["-p", "a"], {"hapto-host"})
        finally:
            notices.subprocess.run = was

    def test_tree_reads_the_crates_from_cargo_s_output(self):
        out = "\n".join([
            "tokio v1.54.1|MIT",
            "tokio v1.54.1|MIT (*)",
            "",
            "hapto-host v0.1.0 (C:\\repo\\crates\\host)|MIT",
            "winapi v0.3.9|MIT/Apache-2.0",
            "unnamed v1.0.0|",
            "hapto-vst3 v0.4.0 (https://github.com/hapto-dev/hapto-vst3-rs?rev=0c1e#0c1e)|MIT OR Apache-2.0",
        ])
        commands = []

        def run(command, **kwargs):
            commands.append(command)
            return subprocess.CompletedProcess(command, 0, stdout=out, stderr="")

        self.assertEqual(self.tree_with(run), {
            ("tokio", "1.54.1", "MIT"),
            ("winapi", "0.3.9", "MIT/Apache-2.0"),
            ("unnamed", "1.0.0", ""),
            ("hapto-vst3", "0.4.0", "MIT OR Apache-2.0"),
        })
        command = commands[0]
        self.assertEqual(command[:3], ["cargo", "tree", "--locked"])
        self.assertEqual(command[command.index("--edges") + 1], "normal,no-proc-macro")
        targets = [command[index + 1] for index, word in enumerate(command) if word == "--target"]
        self.assertEqual(targets, ["x86_64-pc-windows-msvc", "aarch64-apple-darwin"])

    def test_a_cargo_command_that_fails_raises_cargo_s_errors(self):
        def run(command, **kwargs):
            raise subprocess.CalledProcessError(101, command, output="", stderr="error: package `a` not found\n")

        with self.assertRaises(notices.CheckError) as raised:
            self.tree_with(run)
        self.assertIn("error: package `a` not found", str(raised.exception))

    def test_the_builds_cover_each_system_with_its_parts(self):
        def systems(targets):
            names = {"windows": "Windows", "android": "Android", "linux": "Linux", "darwin": "macOS", "ios": "iOS"}
            return {next(name for key, name in names.items() if key in target) for target in targets}

        builds = {label: (covering, targets, arguments) for label, covering, targets, arguments in notices.BUILDS}
        plugin, juce, helper = builds["a plugin"], builds["a plugin for the JUCE adapter"], builds["the page's helper"]
        self.assertEqual(systems(plugin[1]), {"Windows", "Linux", "macOS"})
        self.assertNotIn("--no-default-features", plugin[2])
        self.assertEqual(systems(juce[1]), {"Windows", "Linux", "macOS", "iOS", "Android"})
        self.assertIn("aarch64-pc-windows-msvc", juce[1])
        self.assertEqual(juce[2][-3:], ["--no-default-features", "--features", "cabi"])
        self.assertEqual(systems(helper[1]), {"Linux"})
        self.assertEqual(helper[2][-2:], ["--features", "helper"])
        for covering, _, _ in (plugin, juce, helper):
            self.assertEqual(covering, [notices.PLUGIN])
        for label, system, own in [
            ("an app on Windows", "Windows", []),
            ("an app on Linux", "Linux", [notices.APP_LINUX]),
            ("an app on Linux with PipeWire", "Linux", [notices.APP_LINUX, notices.APP_PIPEWIRE]),
            ("an app on macOS", "macOS", [notices.APP_MACOS]),
        ]:
            covering, targets, arguments = builds[label]
            self.assertEqual(covering, [notices.PLUGIN, notices.APP, *own], label)
            self.assertEqual(systems(targets), {system}, label)
            self.assertIn("standalone", arguments[-1], label)
        self.assertEqual(set(notices.LINUX), {"x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"})
        self.assertEqual(set(notices.MACOS), {"aarch64-apple-darwin", "x86_64-apple-darwin"})

    def run_main(self, crates=(), error=None):
        """Runs `main` on a file that names tokio, with every build carrying
        `crates`, or with `error` raised for the first build."""
        def tree(targets, arguments, own):
            if error:
                raise notices.CheckError(error)
            return set(crates)

        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "THIRD-PARTY-NOTICES"
            path.write_text(self.text(plugin=self.entry(self.TOKIO)), encoding="utf-8")
            was = notices.NOTICES, notices.workspace_crates, notices.tree
            notices.NOTICES, notices.workspace_crates, notices.tree = path, set, tree
            try:
                with contextlib.redirect_stderr(io.StringIO()) as err, contextlib.redirect_stdout(io.StringIO()):
                    status = notices.main()
            finally:
                notices.NOTICES, notices.workspace_crates, notices.tree = was
        return status, err.getvalue()

    def test_main_fails_on_a_problem_and_on_an_error(self):
        tokio = ("tokio", "1.54.1", self.MIT)
        self.assertEqual(self.run_main([tokio]), (0, ""))
        status, err = self.run_main([tokio, ("ts-rs", "12.0.1", self.MIT)])
        self.assertEqual(status, 1)
        self.assertIn("ts-rs 12.0.1", err)
        status, err = self.run_main(error="cargo tree failed")
        self.assertEqual(status, 1)
        self.assertIn("cargo tree failed", err)


class ExampleCoverage(unittest.TestCase):
    def test_a_crate_with_no_reachable_item_fails(self):
        with self.assertRaises(coverage.CheckError):
            coverage.missing_of("hapto-x", [])

    def test_a_check_that_cannot_run_fails_with_its_reason(self):
        was, coverage.library_crates = coverage.library_crates, lambda: {}
        try:
            with contextlib.redirect_stderr(io.StringIO()) as err:
                status = coverage.main()
        finally:
            coverage.library_crates = was
        self.assertEqual(status, 1)
        self.assertIn("no library crate found", err.getvalue())

    def test_missing_names_are_listed(self):
        self.assertEqual(coverage.missing_of("hapto-x", [("a", True), ("b", False)]), ["b"])

    def test_an_unknown_format_version_fails(self):
        with self.assertRaises(coverage.CheckError):
            coverage.check_format({"format_version": coverage.FORMAT_VERSION + 1}, "hapto-x")
        with self.assertRaises(coverage.CheckError):
            coverage.check_format({}, "hapto-x")
        coverage.check_format({"format_version": coverage.FORMAT_VERSION}, "hapto-x")

    def test_methods_are_counted_per_owner_and_hidden_ones_skipped(self):
        def fn(name, docs="", visibility="public", attrs=()):
            return {"name": name, "docs": docs, "visibility": visibility, "attrs": list(attrs),
                    "inner": {"function": {}}}

        example = "```" + chr(10) + "let a = 1;" + chr(10) + "```"
        index = {
            "1": fn("shown", example),
            "2": fn("bare"),
            "3": fn("private", visibility="default"),
            "4": fn("hidden", attrs=[{"other": "#[doc(hidden)]"}]),
            "5": {"name": None, "attrs": [], "inner": {"impl": {"trait": None, "items": [1, 2, 3, 4]}}},
            "6": {"name": None, "attrs": [], "inner": {"impl": {"trait": {"path": "Clone"}, "items": [7]}}},
            "7": fn("clone"),
            "8": fn("provided", example),
        }
        owner = {"inner": {"struct": {"impls": [5, 6]}}}
        trait = {"inner": {"trait": {"items": [8]}}}
        self.assertEqual(coverage.method_ids(index, "struct", owner), ["2", "1"])
        self.assertEqual(coverage.method_ids(index, "trait", trait), ["8"])

    def test_the_method_report_lists_the_bare_ones_and_never_fails(self):
        lines = coverage.method_report("hapto-x", [("A::a", True), ("A::b", False), ("B::c", False)])
        self.assertEqual(lines, ["hapto-x: 1 of 3 public methods have an example", "  A::b", "  B::c"])

    def test_a_type_alias_is_counted_and_another_crates_item_is_not(self):
        example = "```" + chr(10) + "let a = 1;" + chr(10) + "```"

        def item(name, inner, docs=""):
            return {"name": name, "visibility": "public", "attrs": [], "docs": docs, "inner": inner}

        data = {"root": 0, "index": {
            "0": item("hapto_x", {"module": {"items": [1, 2, 3]}}),
            "1": item("Section", {"type_alias": {}}, example),
            "2": item("WriteFn", {"type_alias": {}}),
            # A `pub use` of another crate's item, which this crate's JSON lacks.
            "3": item(None, {"use": {"id": 99, "name": "Value", "is_glob": False}}),
        }}
        self.assertEqual(coverage.Walk(data).run(), [("Section", True), ("WriteFn", False)])

    def test_a_block_that_compiles_counts_and_one_that_does_not_is_refused(self):
        def docs(fence):
            return {"docs": "Text." + chr(10) + fence + chr(10) + "let a = 1;" + chr(10) + "```"}

        for fence in ("```", "```no_run", "```no_run,standalone_crate", "```standalone_crate"):
            self.assertTrue(coverage.has_example(docs(fence)), fence)
        for fence in ("```ignore", "```text", "```compile_fail,E0080", "```standalone_crate,ignore"):
            self.assertFalse(coverage.has_example(docs(fence)), fence)

    def test_only_doc_hidden_hides(self):
        self.assertTrue(coverage.is_hidden({"attrs": [{"other": "#[doc(hidden)]"}]}))
        self.assertFalse(coverage.is_hidden({"attrs": [{"other": '#[doc(alias = "hidden")]'}]}))
        self.assertFalse(coverage.is_hidden({"attrs": ["must_use"]}))


class RunLoom(unittest.TestCase):
    OUTPUT = (
        "     Running unittests src/lib.rs (target/release/deps/hapto_a-0123abcd.exe)\n"
        "test queue::tests::loom_x ... ok\n"
        "     Running unittests src\\lib.rs (target\\release\\deps\\hapto_b-0123abcd.exe)\n"
        "test queue::tests::loom_x ... FAILED\n"
        "test slot::loom_y ... ok\n"
    )

    def test_a_pass_belongs_to_the_crate_that_ran_it(self):
        self.assertEqual(
            loom.passed_models(self.OUTPUT),
            {("hapto_a", ("queue", "tests"), "loom_x"), ("hapto_b", ("slot",), "loom_y")},
        )

    def test_coloured_output_is_read_like_plain_output(self):
        coloured = (
            "\x1b[1m\x1b[92m     Running\x1b[0m unittests src/lib.rs (target/release/deps/hapto_a-0123abcd)\n"
            "test queue::loom_x ... \x1b[32mok\x1b[0m\n"
        )
        self.assertEqual(loom.passed_models(coloured), {("hapto_a", ("queue",), "loom_x")})

    def test_a_source_with_no_model_fails(self):
        was, loom.models_in_source = loom.models_in_source, lambda: (set(), [])
        try:
            with contextlib.redirect_stderr(io.StringIO()) as err:
                status = loom.main()
        finally:
            loom.models_in_source = was
        self.assertEqual(status, 1)
        self.assertIn("no loom model found", err.getvalue())

    def tree(self, files: dict[str, str]):
        """The models and stray calls the scan finds in a repository holding `files`."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for crate in loom.LANE:
                (root / "crates" / crate).mkdir(parents=True)
                (root / "crates" / crate / "Cargo.toml").write_text(
                    f'[package]\nname = "hapto-{crate}"\n', encoding="utf-8"
                )
            for name, text in files.items():
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            return loom.models_in_source(root)

    MODEL = "fn loom_a() {\n    loom::model(|| {});\n}\n"

    def test_a_model_in_a_lane_crates_source_is_found(self):
        models, stray = self.tree({"crates/params/src/queue.rs": self.MODEL})
        self.assertEqual(models, {("hapto_params", ("queue",), "loom_a")})
        self.assertEqual(stray, [])

    def test_a_model_that_bounds_its_search_is_found(self):
        bounded = "fn loom_a() {\n    let mut model = loom::model::Builder::new();\n    model.check(|| {});\n}\n"
        models, stray = self.tree({"crates/host/src/queue.rs": bounded})
        self.assertEqual(models, {("hapto_host", ("queue",), "loom_a")})
        self.assertEqual(stray, [])

    def test_a_model_the_lane_does_not_build_is_stray(self):
        for where in (
            "crates/params/tests/queue.rs",
            "crates/params/benches/queue.rs",
            "crates/ump/src/queue.rs",
            "examples/gain/src/lib.rs",
            "xtask/src/lib.rs",
        ):
            models, stray = self.tree({where: self.MODEL})
            self.assertEqual(models, set(), where)
            self.assertEqual(len(stray), 1, where)
            self.assertIn(where, stray[0])

    def test_a_call_outside_any_function_is_stray(self):
        _, stray = self.tree({"crates/host/src/lib.rs": "loom::model(|| {});\n"})
        self.assertEqual(len(stray), 1)

    def test_a_stray_model_fails_the_run_before_cargo_starts(self):
        was, loom.models_in_source = loom.models_in_source, lambda: ({("a", (), "loom_x")}, ["x.rs: stray"])
        started = []
        run, loom.subprocess.run = loom.subprocess.run, lambda *args, **kwargs: started.append(args)
        try:
            with contextlib.redirect_stderr(io.StringIO()) as err:
                status = loom.main()
        finally:
            loom.models_in_source = was
            loom.subprocess.run = run
        self.assertEqual(started, [])
        self.assertEqual(status, 1)
        self.assertIn("x.rs: stray", err.getvalue())

    def test_build_output_is_not_source(self):
        _, stray = self.tree({"target/debug/build/x/out.rs": self.MODEL})
        self.assertEqual(stray, [])

    def test_same_named_models_in_two_crates_are_two(self):
        ran = ("hapto_a", ("queue", "tests"), "loom_x")
        self.assertTrue(loom.matches(("hapto_a", ("queue",), "loom_x"), ran))
        self.assertFalse(loom.matches(("hapto_b", ("queue",), "loom_x"), ran))
        self.assertFalse(loom.matches(("hapto_a", ("slot",), "loom_x"), ran))


class RunMiri(unittest.TestCase):
    # Stands in for a test binary under the interpreter: it runs the tests
    # that it is handed as libtest does, in JSON.
    BINARY = """
import json, sys, time
failed = False
def say(event, name, **more):
    print(json.dumps({"type": "test", "event": event, "name": name, **more}), flush=True)
print("warning: a line of the interpreter's own")
for name in sys.argv[1:]:
    say("started", name)
    if name == "slow":
        time.sleep(60)
    if name == "stops":
        print("error: Undefined Behavior: a read out of bounds", flush=True)
        sys.exit(1)
    if name == "fails":
        failed = True
        say("failed", name, stdout="left != right")
    elif name == "ignored":
        say("ignored", name)
    else:
        say("ok", name)
    if name == "stops after":
        print("error: Undefined Behavior: a thread read what was freed", flush=True)
        sys.exit(1)
sys.exit(101 if failed else 0)
"""

    def batch(self, *names: str, program: str = BINARY, budget: float = 30):
        """What a batch of `names` left in the results, and what it printed."""
        results = miri.Results()
        with contextlib.redirect_stdout(io.StringIO()) as out:
            miri.run_batch([sys.executable, "-c", program], list(names), dict(os.environ), "crate", results, budget)
        return results, out.getvalue()

    def test_every_test_of_a_batch_is_counted(self):
        results, _ = self.batch("one", "ignored", "two")
        self.assertEqual(set(results.times), {"crate one", "crate two"})
        self.assertEqual((results.ignored, results.failed), ({"crate ignored"}, {}))

    def test_a_test_that_fails_is_reported_with_its_output(self):
        results, out = self.batch("one", "fails", "two")
        self.assertEqual(results.failed, {"crate fails": "the test failed"})
        self.assertIn("left != right", out)
        self.assertEqual(set(results.times), {"crate one", "crate two"})

    def test_a_test_that_stops_the_interpreter_fails_and_the_rest_still_run(self):
        results, out = self.batch("one", "stops", "two")
        self.assertEqual(results.failed, {"crate stops": "the interpreter stopped"})
        self.assertIn("Undefined Behavior", out)
        self.assertEqual(set(results.times), {"crate one", "crate two"})

    def test_a_stop_after_a_test_s_end_fails_it_and_the_rest_still_run(self):
        # A thread that outlives its test can stop the interpreter between two
        # tests, or after the last one.
        for names in (["one", "stops after", "two"], ["one", "two", "stops after"]):
            results, out = self.batch(*names)
            why = "the interpreter stopped after this test's end (exit code 1)"
            self.assertEqual(results.failed, {"crate stops after": why})
            self.assertIn("a thread read what was freed", out)
            self.assertEqual(set(results.times), {"crate one", "crate two"})

    def test_a_stop_after_a_test_s_end_shows_beside_a_test_that_failed(self):
        results, _ = self.batch("fails", "stops after")
        self.assertEqual(sorted(results.failed), ["crate fails", "crate stops after"])

    def test_a_test_over_the_budget_is_stopped_by_name_and_the_rest_still_run(self):
        results, _ = self.batch("one", "slow", "two", budget=1)
        self.assertEqual(list(results.failed), ["crate slow"])
        self.assertIn("less work under Miri", results.failed["crate slow"])
        self.assertEqual(set(results.times), {"crate one", "crate two"})

    def test_a_binary_that_runs_no_test_fails_once(self):
        results, out = self.batch("one", program="print('error: could not compile')")
        self.assertEqual(results.failed, {"crate": "no test ran (exit code 0)"})
        self.assertIn("could not compile", out)

    def test_a_batch_that_runs_only_some_of_its_tests_fails(self):
        program = self.BINARY.replace("sys.argv[1:]", '[name for name in sys.argv[1:] if name != "gone"]')
        results, _ = self.batch("one", "gone", program=program)
        self.assertEqual(results.failed, {"crate": "no test ran (exit code 0)"})

    def test_an_error_of_the_script_s_own_fails_the_run_and_the_rest_still_run(self):
        results, ran = miri.Results(), []

        def act(item: int) -> None:
            if item == 1:
                raise RuntimeError("can't start new thread")
            ran.append(item)

        with contextlib.redirect_stdout(io.StringIO()) as out:
            miri.each([0, 1, 2, 3], act, 2, results)
        self.assertEqual(sorted(ran), [0, 2, 3])
        self.assertIn("can't start new thread", results.failed["run-miri.py"])
        self.assertIn("in act", out.getvalue())

    def test_a_listed_test_that_never_ran_fails_the_run(self):
        results, _ = self.batch("one", "ignored", "fails")
        with contextlib.redirect_stdout(io.StringIO()) as out:
            results.account_for(["crate one", "crate ignored", "crate fails"])
            self.assertEqual(list(results.failed), ["crate fails"])
            results.account_for(["crate one", "crate gone"])
        self.assertEqual(results.failed["1 of the 2 tests listed"], "they didn't run")
        self.assertIn("crate gone", out.getvalue())

    def test_stopping_the_run_ends_its_processes_and_starts_no_other(self):
        results = miri.Results()
        command = [sys.executable, "-c", self.BINARY]
        environment = dict(os.environ)
        with contextlib.redirect_stdout(io.StringIO()):
            batch = threading.Thread(target=miri.run_batch, args=(command, ["slow", "two"], environment, "crate", results))
            batch.start()
            while not results.running:
                time.sleep(0.01)
            results.stop_all()
            batch.join(20)
            self.assertFalse(batch.is_alive())
            miri.run_batch(command, ["one"], environment, "crate", results)
        self.assertEqual((results.times, results.failed, results.running), ({}, {}, set()))

    def test_batches_hold_every_test_once_and_shrink(self):
        names = [str(number) for number in range(815)]
        batches = miri.batches(names, 4)
        self.assertEqual(sorted(sum(batches, [])), sorted(names))
        sizes = [len(batch) for batch in batches]
        self.assertEqual(sizes, sorted(sizes, reverse=True))
        self.assertEqual((sizes[0], sizes[-1]), (102, 20))
        # Each takes one test in eight of those left, so no batch holds a
        # whole module.
        self.assertEqual(batches[0][:3], ["0", "8", "16"])

    def test_few_tests_go_in_one_batch(self):
        names = [str(number) for number in range(39)]
        self.assertEqual(miri.batches(names, 4), [names])
        self.assertEqual(miri.batches([], 4), [])

    def missed(self, source: str, lints: str = "\n[lints]\nworkspace = true\n", file: str = "crates/new/src/lib.rs") -> list[str]:
        """The crates that no lane runs, in a repository of one with `source`
        in `file` and the manifest's `lints`."""
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / file
            path.parent.mkdir(parents=True)
            path.write_text(source, encoding="utf-8")
            crate = Path(directory, *Path(file).parts[: 1 if file.startswith("xtask") else 2])
            (crate / "Cargo.toml").write_text(f'[package]\nname = "hapto-new"\n{lints}', encoding="utf-8")
            return miri.crates_missed(Path(directory))

    def test_a_crate_that_allows_unsafe_code_needs_a_lane(self):
        self.assertEqual(self.missed("fn safe() {}\n"), [])
        self.assertEqual(self.missed('#[allow(unsafe_code, reason = "a call")]\nfn a() {}\n'), ["hapto-new"])
        self.assertEqual(self.missed("#[expect(\n    unsafe_code,\n)]\nfn a() {}\n"), ["hapto-new"])
        self.assertEqual(self.missed("#[allow(dead_code, unsafe_code)]\nfn a() {}\n"), ["hapto-new"])
        self.assertEqual(self.missed("#[allow(\n    clippy::all,\n    unsafe_code\n)]\nfn a() {}\n"), ["hapto-new"])

    def test_unsafe_code_outside_a_crate_s_source_needs_a_lane_too(self):
        source = "#![allow(unsafe_code)]\n"
        for file in ("crates/new/tests/gate.rs", "crates/new/build.rs", "examples/new/src/lib.rs", "xtask/src/main.rs"):
            self.assertEqual(self.missed(source, file=file), ["hapto-new"], file)

    def test_a_crate_without_the_workspace_s_lints_needs_a_lane(self):
        self.assertEqual(self.missed("fn safe() {}\n", lints=""), ["hapto-new"])

    def test_every_crate_of_this_repository_that_allows_unsafe_code_has_a_lane_or_a_reason(self):
        self.assertEqual(miri.crates_missed(), [])


class ShapeAppendOnly(unittest.TestCase):
    BASE = "# note\nversion 2 shape aaaa\nversion 3 shape bbbb\n"

    def test_an_appended_line_passes(self):
        self.assertEqual(shape.problems(self.BASE, self.BASE + "version 4 shape cccc\n"), [])

    def test_an_overwritten_line_fails(self):
        head = "version 2 shape aaaa\nversion 3 shape ffff\n"
        self.assertEqual(len(shape.problems(self.BASE, head)), 1)

    def test_a_removed_line_fails(self):
        self.assertEqual(len(shape.problems(self.BASE, "version 2 shape aaaa\n")), 1)

    def test_a_comment_edit_passes(self):
        head = "# another note\nversion 2 shape aaaa\nversion 3 shape bbbb\n"
        self.assertEqual(shape.problems(self.BASE, head), [])

    def test_an_indented_comment_is_a_comment(self):
        head = "  # an indented note\nversion 2 shape aaaa\nversion 3 shape bbbb\n"
        self.assertEqual(shape.problems(self.BASE, head), [])
        self.assertEqual(shape.version_lines(head), ["version 2 shape aaaa", "version 3 shape bbbb"])

    def test_a_file_with_no_version_line_fails(self):
        self.assertTrue(shape.problems(self.BASE, "# nothing\n"))
        self.assertTrue(shape.problems("# nothing\n", self.BASE))
        self.assertTrue(shape.problems(None, ""))

    def test_a_new_file_passes(self):
        self.assertEqual(shape.problems(None, self.BASE), [])

    def test_a_base_this_clone_lacks_is_no_base(self):
        self.assertTrue(shape.known("HEAD"))
        self.assertFalse(shape.known("0" * 40))


def bash() -> str | None:
    """A bash that can run the script: Git's own on Windows, where `bash` on
    the path may be WSL's."""
    git = shutil.which("git")
    if git and os.name == "nt":
        for parent in Path(git).resolve().parents:
            if (parent / "bin" / "bash.exe").is_file():
                return str(parent / "bin" / "bash.exe")
        return None
    return shutil.which("bash")


class RunBenches(unittest.TestCase):
    @unittest.skipUnless(bash() and shutil.which("git"), "needs bash and git")
    def test_a_failing_run_leaves_the_checkout_where_it_was(self):
        script = (SCRIPTS / "run-benches.sh").read_text(encoding="utf-8").replace("\r\n", "\n")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            repo, tools = root / "repo", root / "tools"
            (repo / "crates/ump/benches").mkdir(parents=True)
            tools.mkdir()
            (tools / "cargo").write_text("#!/bin/sh\nexit 1\n", encoding="utf-8", newline="\n")
            (repo / "run-benches.sh").write_text(script, encoding="utf-8", newline="\n")
            (repo / "crates/ump/benches/iai.rs").write_text("// base\n", encoding="utf-8")

            def git(*args):
                done = subprocess.run(
                    ["git", "-c", "user.name=t", "-c", "user.email=t@t", *args],
                    cwd=repo, check=True, capture_output=True, text=True,
                )
                return done.stdout.strip()

            git("init", "-q", "-b", "work")
            git("add", ".")
            git("commit", "-qm", "base")
            base = git("rev-parse", "HEAD")
            (repo / "later.txt").write_text("later\n", encoding="utf-8")
            git("add", ".")
            git("commit", "-qm", "later")
            env = dict(os.environ, PATH=f"{tools}{os.pathsep}{os.environ['PATH']}")
            run = subprocess.run([bash(), "run-benches.sh", base], cwd=repo, env=env, capture_output=True)
            self.assertNotEqual(run.returncode, 0)
            self.assertEqual(git("symbolic-ref", "--short", "HEAD"), "work")


if __name__ == "__main__":
    unittest.main()
