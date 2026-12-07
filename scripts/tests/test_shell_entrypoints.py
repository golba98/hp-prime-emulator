"""Exercise shell contracts through fake commands, never Cargo or hardware."""

import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def fake_cargo(directory):
    """Put a cargo that reports its call first on PATH; return the environment."""
    cargo = directory / "cargo"
    cargo.write_text(
        "#!/usr/bin/env python3\n"
        "import json, os, sys\n"
        "print(json.dumps({'args': sys.argv[1:], 'cwd': os.getcwd(), "
        "'target': os.environ['CARGO_TARGET_DIR']}))\n"
        "sys.exit(int(os.environ.get('FAKE_CARGO_EXIT', '0')))\n"
    )
    cargo.chmod(0o755)
    environment = dict(os.environ, PATH=f"{directory}:{os.environ['PATH']}")
    environment.pop("CARGO_TARGET_DIR", None)
    return environment


class ShellEntrypointTests(unittest.TestCase):
    def test_cargo_arguments_directory_target_and_exit_code(self):
        with tempfile.TemporaryDirectory(prefix="prime scripts ") as temporary:
            directory = Path(temporary)
            environment = fake_cargo(directory)
            canonical_root = Path(
                subprocess.check_output(
                    [
                        "git",
                        "-C",
                        str(ROOT),
                        "rev-parse",
                        "--path-format=absolute",
                        "--git-common-dir",
                    ],
                    text=True,
                ).strip()
            ).parent
            for arguments in (
                ["check", "--workspace", "--all-targets"],
                ["test", "--workspace", "--all-targets"],
                ["run", "--bin", "ppl", "--", "device", "detect"],
                ["run", "--", "a path with spaces"],
            ):
                result = subprocess.run(
                    [str(ROOT / "scripts/emulator/run.sh"), *arguments],
                    cwd=directory,
                    env=environment,
                    capture_output=True,
                    text=True,
                    timeout=10,
                    check=True,
                )
                value = json.loads(result.stdout)
                self.assertEqual(value["args"], arguments)
                self.assertEqual(Path(value["cwd"]), ROOT)
                self.assertEqual(
                    Path(value["target"]).resolve(),
                    (
                        canonical_root.parent
                        / ".cache/prime-emulator-target-compact"
                    ).resolve(),
                )
            environment["FAKE_CARGO_EXIT"] = "37"
            result = subprocess.run(
                [str(ROOT / "scripts/emulator/run.sh"), "check"],
                env=environment,
                capture_output=True,
                timeout=10,
            )
            self.assertEqual(result.returncode, 37)

    def test_explicit_target_is_made_canonical_before_it_exists(self):
        # GNU `realpath -m` is not available on macOS; the script must still
        # accept a target that does not exist yet, absolute or relative.
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary).resolve()
            self.assertNotIn(" ", str(directory))
            environment = fake_cargo(directory)
            for name, spelling in (
                ("absolute", str(directory / "missing" / ".." / "absolute")),
                ("relative", os.path.relpath(directory / "relative", ROOT)),
            ):
                expected = directory / name
                self.assertFalse(expected.exists())
                result = subprocess.run(
                    [str(ROOT / "scripts/emulator/run.sh"), "check"],
                    cwd=directory,
                    env=dict(environment, CARGO_TARGET_DIR=spelling),
                    capture_output=True,
                    text=True,
                    timeout=10,
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(
                    json.loads(result.stdout)["target"], str(expected)
                )
                self.assertTrue(expected.is_dir())
            self.assertFalse((directory / "missing").exists())

    def test_target_with_a_space_is_refused_and_not_created(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary).resolve()
            environment = fake_cargo(directory)
            target = directory / "has space" / "target"
            result = subprocess.run(
                [str(ROOT / "scripts/emulator/run.sh"), "check"],
                env=dict(environment, CARGO_TARGET_DIR=str(target)),
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(result.returncode, 2)
            self.assertIn("space-free CARGO_TARGET_DIR", result.stderr)
            self.assertEqual(result.stdout, "")
            self.assertFalse(target.parent.exists())

    def test_giac_helper_build_runs_beside_its_source_through_a_symlink(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary).resolve()
            compiler = directory / "c++"
            compiler.write_text(
                "#!/usr/bin/env python3\n"
                "import json, os, sys\n"
                "print(json.dumps({'args': sys.argv[1:], "
                "'cwd': os.getcwd()}))\n"
            )
            compiler.chmod(0o755)
            link = directory / "build-giac-helper"
            link.symlink_to(ROOT / "tools/giac-helper/build.sh")
            output = directory / "helper"
            environment = dict(
                os.environ,
                PATH=f"{directory}:{os.environ['PATH']}",
                PPL_CAS_OUTPUT=str(output),
            )
            for name in ("CXX", "CPPFLAGS", "LDFLAGS"):
                environment.pop(name, None)
            result = subprocess.run(
                ["bash", str(link)],
                cwd=directory,
                env=environment,
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            value = json.loads(result.stdout)
            self.assertEqual(Path(value["cwd"]), ROOT / "tools/giac-helper")
            self.assertEqual(
                value["args"],
                [
                    "-std=c++17",
                    "-O2",
                    "-DHAVE_CONFIG_H",
                    "main.cc",
                    "-lgiac",
                    "-o",
                    str(output),
                ],
            )

    def test_factory_extraction_offset_spaces_and_non_overwrite_flag(self):
        with tempfile.TemporaryDirectory(prefix="prime factory ") as temporary:
            directory = Path(temporary)
            image = directory / "factory image.dat"
            image.write_bytes(
                bytes(8192) + b"\xeb\x00\x00BXC.OS.1" + bytes(20)
            )
            output = directory / "factory output"
            tool = directory / "mcopy"
            tool.write_text(
                "#!/usr/bin/env python3\n"
                "import json, os, pathlib, sys\n"
                "pathlib.Path(os.environ['MCOPY_LOG']).write_text(\n"
                "    json.dumps(sys.argv[1:]))\n"
                "(pathlib.Path(sys.argv[-1]) / "
                "'programs/misc').mkdir(parents=True)\n"
            )
            tool.chmod(0o755)
            log = directory / "mcopy.json"
            result = subprocess.run(
                [
                    str(ROOT / "scripts/emulator/prepare_factory_a.sh"),
                    str(image),
                    str(output),
                ],
                env=dict(
                    os.environ,
                    PATH=f"{directory}:{os.environ['PATH']}",
                    MCOPY_LOG=str(log),
                ),
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(
                json.loads(log.read_text()),
                [
                    "-s",
                    "-n",
                    "-i",
                    f"{image}@@8192",
                    "::/*",
                    f"{output}/A/",
                ],
            )

    def test_factory_copy_failure_preserves_exit_and_does_not_report_success(
        self,
    ):
        with tempfile.TemporaryDirectory(
            prefix="failed factory "
        ) as temporary:
            directory = Path(temporary)
            image = directory / "image.dat"
            image.write_bytes(b"\0\0\0BXC.OS.1")
            tool = directory / "mcopy"
            tool.write_text("#!/bin/sh\nexit 29\n")
            tool.chmod(0o755)
            result = subprocess.run(
                [
                    str(ROOT / "scripts/emulator/prepare_factory_a.sh"),
                    str(image),
                    str(directory / "out"),
                ],
                env=dict(os.environ, PATH=f"{directory}:{os.environ['PATH']}"),
                capture_output=True,
                text=True,
                timeout=10,
                check=False,
            )
            self.assertEqual(result.returncode, 29)
            self.assertNotIn("factory A: tree in", result.stdout)

    def test_show_tree_forwards_depth_and_failure(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            tool = directory / "tree"
            tool.write_text('#!/bin/sh\nprintf "%s\\n" "$PWD" "$@"\nexit 17\n')
            tool.chmod(0o755)
            result = subprocess.run(
                [str(ROOT / "scripts/maintenance/show-tree.sh"), "3"],
                env=dict(os.environ, PATH=f"{directory}:{os.environ['PATH']}"),
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(result.returncode, 17)
            self.assertEqual(
                result.stdout.splitlines()[:4], [str(ROOT), "-a", "-L", "3"]
            )


if __name__ == "__main__":
    unittest.main()
