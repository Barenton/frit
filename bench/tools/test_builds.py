#!/usr/bin/env python3
"""Tests that the benchmark builds use the compiler they say they do. Run with
`python3 bench/tools/test_builds.py`. Needs git and a Rust toolchain.

generate.sh and wide/studio.sh run in a repository of their own, whose compiler only writes
which commit it is of. The other tools they call do nothing."""

import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

BENCH = pathlib.Path(__file__).resolve().parents[1]
COPIED = [
    "commit.sh", "compiler.sh", "generate.sh", "schemas/frit.frit", "schemas/frit.lock",
    "wide/studio.sh",
    "wide/network/wide.frit",
]
IGNORED = "/target\n/tools\n/bench/generated\n/bench/wide/studio/generated\n"
CARGO = '[package]\nname = "frit"\nversion = "0.0.0"\nedition = "2021"\n'
COMPILER = """
fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments[0] == "--version" {
        println!("frit MARK");
        return;
    }
    let config = arguments.last().filter(|_| arguments.len() > 1);
    let name = config.map_or("frit", |path| path.trim_end_matches(".toml"));
    let server = format!("generated/{name}/server");
    std::fs::create_dir_all(&server).unwrap();
    std::fs::write(format!("{server}/Link.luau"), "-- 1\\n-- 2\\n-- 3\\n-- MARK\\n").unwrap();
}
"""
# Older than anything that is built here, as a commit's files are when they are extracted.
LONG_AGO = "2001-01-01T00:00:00Z"


class Builds(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = pathlib.Path(directory.name) / "repository"
        for name in COPIED:
            path = self.root / "bench" / name
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(BENCH / name, path)
        (self.root / "bench/wide/studio").mkdir()
        (self.root / "rokit.toml").write_text('zap = "a/zap@1.0.0"\n')
        (self.root / "Cargo.toml").write_text(CARGO)
        (self.root / ".gitignore").write_text(IGNORED)
        tools = self.root / "tools"
        tools.mkdir()
        for name in ("zap", "blink", "blinkblox", "rojo"):
            (tools / name).write_text(
                '#!/bin/sh\n[ "$1" != build ] || echo place >"$4"\n' if name == "rojo"
                else "#!/bin/sh\n"
            )
            (tools / name).chmod(0o755)
        self.environment = {
            name: value for name, value in os.environ.items()
            if not name.startswith(("GIT_", "CARGO_TARGET_", "CARGO_BUILD_", "FRIT"))
        }
        self.environment.update({
            "PATH": f"{tools}{os.pathsep}{os.environ['PATH']}",
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_AUTHOR_NAME": "test", "GIT_AUTHOR_EMAIL": "test", "GIT_AUTHOR_DATE": LONG_AGO,
            "GIT_COMMITTER_NAME": "test", "GIT_COMMITTER_EMAIL": "test",
            "GIT_COMMITTER_DATE": LONG_AGO,
        })
        self.run_in("git", "init", "-q")
        self.commits = {mark: self.commit(mark) for mark in ("first", "second", "third")}

    def run_in(self, *command, **environment):
        finished = subprocess.run(
            command, cwd=self.root, env={**self.environment, **environment},
            capture_output=True, text=True,
        )
        self.assertEqual(finished.returncode, 0, finished.stderr)
        return finished.stdout.strip()

    def commit(self, mark):
        (self.root / "src").mkdir(exist_ok=True)
        (self.root / "src/main.rs").write_text(COMPILER.replace("MARK", mark))
        self.run_in("cargo", "generate-lockfile", "--offline", "--quiet")
        self.run_in("git", "add", "-A")
        self.run_in("git", "commit", "-q", "-m", mark)
        return self.run_in("git", "rev-parse", "HEAD")

    def mark(self, build):
        """The commit of the compiler that wrote a build's server."""
        return (self.root / "bench" / build / "server/Link.luau").read_text().split()[-1]

    def misled(self):
        """Ways to have Cargo hand out or run the compiler of the first commit: the settings that
        do, with it built where they say."""
        other = self.root.parent / "other"
        self.run_in("git", "worktree", "add", "-q", str(other), self.commits["first"])
        shared = str(self.root.parent / "elsewhere")
        manifest = str(other / "Cargo.toml")
        build = ("cargo", "build", "--quiet", "--release", "--manifest-path", manifest)
        self.run_in(*build, CARGO_TARGET_DIR=shared)
        # Where these scripts and a plain build in this checkout keep theirs.
        for inside in ("target", "target/bench-compiler", "target/wide-studio/base-target"):
            self.run_in(*build, CARGO_TARGET_DIR=str(self.root / inside))
        host = re.search("^host: (.*)$", self.run_in("rustc", "-vV"), re.MULTILINE)[1]
        runner = f"CARGO_TARGET_{host.upper().replace('-', '_')}_RUNNER"
        return (
            {}, {"CARGO_TARGET_DIR": shared}, {"CARGO_BUILD_BUILD_DIR": shared},
            {runner: "true"}, {"CARGO_BUILD_TARGET": host},
        )

    def test_each_baseline_is_compiled_by_its_own_revision(self):
        # A branch with the name of a commit's short form is another commit.
        self.run_in("git", "branch", self.commits["first"][:7], self.commits["second"])
        misled = self.misled()
        for mark, environment in (("first", misled[0]), ("second", misled[1]),
                                  ("first", misled[2]), ("second", misled[3])):
            with self.subTest(mark, **environment):
                place = str(self.root.parent / "wide.rbxl")
                self.run_in("sh", "bench/wide/studio.sh", self.commits[mark], place, **environment)
                self.assertEqual(self.mark("wide/studio/generated/base"), mark)
                self.assertEqual(self.mark("wide/studio/generated/head"), "third")
                builds = (self.root / "bench/wide/studio/generated/Builds.luau").read_text()
                self.assertRegex(builds, f'Base = "{self.commits[mark]} {self.commits[mark][:7]}')

    def build(self, **environment):
        """Runs generate.sh and returns what it says it built."""
        self.run_in("sh", "bench/generate.sh", **environment)
        written = (self.root / "bench/generated/Build.luau").read_text()
        return dict(re.findall(r'^\t(\w+) = "?([^",]*)"?,$', written, re.MULTILINE))

    def test_the_subjects_are_compiled_by_the_commit_they_record(self):
        misled = self.misled()
        config = self.root.parent / ".cargo/config.toml"
        config.parent.mkdir()
        for environment in (*misled, None):
            if environment is None:
                shared = misled[1]["CARGO_TARGET_DIR"]
                config.write_text(f'[build]\nbuild-dir = "{shared}"\ntarget-dir = "{shared}"\n')
            with self.subTest(environment):
                build = self.build(**(environment or {}))
                self.assertEqual(build["Commit"], self.commits["third"])
                self.assertEqual(self.run_in("git", "status", "--porcelain"), "")
                self.assertEqual((build["Changed"], build["Frit"]), ("false", "third"))
                self.assertEqual(self.mark("generated/frit"), "third")
                self.assertEqual(self.mark("generated/frit-batched"), "third")

    def fails(self, *command, **environment):
        failed = subprocess.run(
            command, cwd=self.root, capture_output=True,
            env={**self.environment, **environment},
        )
        self.assertNotEqual(failed.returncode, 0)

    def test_a_build_that_fails_leaves_none_to_measure(self):
        given = self.root.parent / "given"
        given.write_text("#!/bin/sh\n[ $# = 1 ] && echo frit 1 && exit\nexit 42\n")
        given.chmod(0o755)
        source = self.root / "src/main.rs"
        for environment in ({"FRIT": str(given)}, {"FRIT": "true"}, {}):
            with self.subTest(**environment):
                self.build()
                if not environment:
                    source.write_text("not Rust")
                self.fails("sh", "bench/generate.sh", **environment)
                self.assertFalse((self.root / "bench/generated/Build.luau").exists())

    def test_a_wide_build_that_fails_leaves_none_to_measure(self):
        place = str(self.root.parent / "wide.rbxl")
        attributes = self.root / ".git/info/attributes"
        # A revision there is not, one without its Cargo.toml and one that does not compile.
        broken = self.commit("broken\\")
        for revision, left_out in (("absent", ""), (self.commits["first"], "Cargo.toml"),
                                   (broken, "")):
            with self.subTest(revision, left_out=left_out):
                self.run_in("git", "checkout", "-q", self.commits["third"])
                attributes.write_text("")
                self.run_in("sh", "bench/wide/studio.sh", self.commits["first"], place)
                self.assertTrue(os.path.exists(place))
                if left_out:
                    attributes.write_text(f"{left_out} export-ignore\n")
                self.fails("sh", "bench/wide/studio.sh", revision, place)
                self.assertFalse((self.root / "bench/wide/studio/generated/Builds.luau").exists())
                self.assertFalse(os.path.exists(place))

    def test_builds_the_checkout_it_is_run_in(self):
        self.build()
        other = self.root.parent / "other"
        shutil.copytree(self.root, other)
        self.build(CDPATH=str(other))
        self.assertTrue((other / "bench/generated/Build.luau").exists())
        # And clears that one only, also when the first thing it needs is not there.
        (self.root / "bench/schemas").rename(self.root / "schemas")
        self.fails("sh", "bench/generate.sh", CDPATH=str(other))
        self.assertFalse((self.root / "bench/generated/Build.luau").exists())
        self.assertTrue((other / "bench/generated/Build.luau").exists())

    def test_each_script_works_in_its_own_checkout(self):
        other = self.root.parent / "other"
        shutil.copytree(self.root, other)
        self.commit("fourth")
        commit = self.run_in("git", "rev-parse", "HEAD").strip()
        found = {"CDPATH": str(other)}
        self.assertEqual(self.run_in("sh", "bench/commit.sh", **found).split()[0], commit)
        self.run_in("sh", "bench/wide/studio.sh", commit, str(self.root.parent / "a.rbxl"), **found)
        self.assertEqual(self.mark("wide/studio/generated/head"), "fourth")
        self.assertFalse((other / "bench/wide/studio/generated").exists())
        # compiler.sh is given folders, which are in the one it is run in.
        shutil.copytree(self.root / "src", self.root / "checkout/src")
        shutil.copy(self.root / "Cargo.toml", self.root / "checkout")
        shutil.copy(self.root / "Cargo.lock", self.root / "checkout")
        shutil.copytree(self.root / "checkout", other / "checkout")
        binary = self.run_in("sh", "bench/compiler.sh", "checkout", "target/given", **found)
        self.assertTrue(binary.startswith(str(self.root)), binary)

    def test_the_commit_is_that_of_the_files_that_are_compiled(self):
        other = self.root.parent / "other"
        self.run_in("git", "worktree", "add", "-q", str(other), self.commits["first"])
        build = self.build(GIT_DIR=str(other / ".git"), GIT_WORK_TREE=str(other))
        self.assertEqual((build["Commit"], build["Changed"], build["Frit"]),
                         (self.commits["third"], "false", "third"))
        # Another commit put in the place of the first one is not it.
        self.run_in("git", "replace", self.commits["first"], self.commits["second"])
        place = str(self.root.parent / "wide.rbxl")
        self.run_in("sh", "bench/wide/studio.sh", self.commits["first"], place)
        self.assertEqual(self.mark("wide/studio/generated/base"), "first")
        # Files that Git was told to say nothing about may be another commit's too.
        for hiding in ("assume-unchanged", "skip-worktree"):
            with self.subTest(hiding):
                self.run_in("git", "update-index", f"--{hiding}", "src/main.rs")
                self.assertEqual(self.build()["Changed"], "true")
                self.run_in("git", "update-index", f"--no-{hiding}", "src/main.rs")
        self.assertEqual(self.build()["Changed"], "false")

    def test_without_a_checkout_the_commit_is_unknown(self):
        (self.root / ".git").rename(self.root.parent / "elsewhere.git")
        build = self.build()
        self.assertEqual((build["Commit"], build["Changed"]), ("unknown", "true"))
        # Not that of a repository the files happen to be in either.
        (self.root.parent / "elsewhere.git").rename(self.root.parent / ".git")
        self.assertEqual(self.build()["Commit"], "unknown")

    def test_a_compiler_that_may_be_of_another_commit_is_recorded_as_changed(self):
        self.build()
        given = self.root.parent / "given"
        shutil.copy(self.root / "target/bench-compiler/release/frit", given)
        self.assertEqual(self.build(FRIT=str(given))["Changed"], "true")
        with open(self.root / "src/main.rs", "a", encoding="utf-8") as file:
            file.write("// not committed\n")
        self.assertEqual(self.build()["Changed"], "true")


if __name__ == "__main__":
    unittest.main()
