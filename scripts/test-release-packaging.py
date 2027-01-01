#!/usr/bin/env python3
"""Deterministic smoke tests for release scripts; no macOS/Windows toolchain needed."""

import hashlib
import importlib.util
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import unittest

try:
    import tomllib  # type: ignore[import-not-found]
except ModuleNotFoundError:
    tomllib = None

ROOT = pathlib.Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"


def read_workspace_version() -> str:
    cargo_toml = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    if tomllib is not None:
        return tomllib.loads(cargo_toml)["workspace"]["package"]["version"]
    section_match = re.search(
        r"(?ms)^\[workspace\.package\]\s*(.*?)(?:^\[|\Z)",
        cargo_toml,
    )
    if not section_match:
        raise AssertionError("[workspace.package] not found in Cargo.toml")
    version_match = re.search(r'(?m)^version\s*=\s*"([^"]+)"', section_match.group(1))
    if not version_match:
        raise AssertionError("workspace package version not found in Cargo.toml")
    return version_match.group(1)


def load_manifest():
    spec = importlib.util.spec_from_file_location("release_manifest", SCRIPTS / "release-manifest.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class PackagingTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.directory = pathlib.Path(self.temporary.name)
        self.manifest = load_manifest()

    def tearDown(self):
        self.temporary.cleanup()

    def run_manifest(self, version="1.2.3-beta.1"):
        return subprocess.run(
            [sys.executable, str(SCRIPTS / "release-manifest.py"), "--dir", str(self.directory),
             "--version", version, "--repo", "example/githunk"],
            text=True, capture_output=True,
        )

    def packages(self):
        suffixes = [
            "macos-aarch64.zip", "macos-aarch64.dmg",
            "macos-x86_64.zip", "macos-x86_64.dmg",
            "windows-x86_64-setup.exe", "windows-aarch64-setup.exe",
            "linux-x86_64.tar.gz", "linux-aarch64.tar.gz",
        ]
        for suffix in suffixes:
            (self.directory / f"GitHunk-1.2.3-beta.1-{suffix}").write_bytes(b"package\x00" + suffix.encode())

    def test_manifest_keys_urls_sizes_and_checksums(self):
        self.packages()
        (self.directory / "README.txt").write_text("not an updater package", encoding="utf-8")
        result = self.run_manifest()
        self.assertEqual(result.returncode, 0, result.stderr)
        manifest = json.loads((self.directory / "latest.json").read_text())
        self.assertEqual(set(manifest["assets"]), self.manifest.EXPECTED_KEYS)
        sums = dict(line.split("  ", 1)[::-1] for line in (self.directory / "SHA256SUMS.txt").read_text().splitlines())
        self.assertIn("latest.json", sums)
        self.assertIn("README.txt", sums)
        for key, asset in manifest["assets"].items():
            name = asset["url"].rsplit("/", 1)[1]
            data = (self.directory / name).read_bytes()
            self.assertEqual(asset["size"], len(data))
            self.assertEqual(asset["sha256"], hashlib.sha256(data).hexdigest())
            self.assertEqual(asset["sha256"], sums[name])
            self.assertTrue(asset["url"].startswith("https://github.com/example/githunk/releases/download/v1.2.3-beta.1/"))
        self.assertEqual(sums["latest.json"], hashlib.sha256((self.directory / "latest.json").read_bytes()).hexdigest())

    def test_manifest_rejects_missing_duplicate_and_empty_assets(self):
        self.assertNotEqual(self.run_manifest().returncode, 0)
        self.packages()
        (self.directory / "GitHunk-1.2.3-beta.1-macos-aarch64-dmg.dmg").write_bytes(b"duplicate")
        result = self.run_manifest()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("duplicate", result.stderr)
        (self.directory / "GitHunk-1.2.3-beta.1-macos-aarch64-dmg.dmg").unlink()
        (self.directory / "GitHunk-1.2.3-beta.1-macos-aarch64.zip").write_bytes(b"")
        self.assertNotEqual(self.run_manifest().returncode, 0)

    def test_windows_staging_infers_pe_architecture_and_calls_nsis(self):
        import struct
        fake_bin = self.directory / "bin"
        fake_bin.mkdir()
        pe = bytearray(256)
        pe[:2] = b"MZ"
        struct.pack_into("<I", pe, 0x3C, 64)
        pe[64:68] = b"PE\0\0"
        struct.pack_into("<H", pe, 68, 0xAA64)
        executable = self.directory / "GitHunk.exe"
        executable.write_bytes(pe)
        makensis = fake_bin / "makensis"
        makensis.write_text(
            "#!/usr/bin/env python3\n"
            "import pathlib, sys\n"
            "out = next(arg.split('=', 1)[1] for arg in sys.argv if arg.lstrip('/-').startswith('DOUT='))\n"
            "pathlib.Path(out).write_bytes(b'MZ installer')\n"
        )
        makensis.chmod(0o755)
        environment = dict(os.environ, PATH=f"{fake_bin}{os.pathsep}{os.environ['PATH']}")
        result = subprocess.run(
            ["bash", str(SCRIPTS / "bundle-windows.sh"), "--bin", str(executable),
             "--out", str(self.directory / "stage"), "--setup-out", str(self.directory / "out"),
             "--require-installer"], env=environment, text=True, capture_output=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.directory / "stage/GitHunk/GitHunk.exe").read_bytes(), bytes(pe))
        self.assertTrue((self.directory / "stage/GitHunk/LICENSE.txt").is_file())
        workspace_version = read_workspace_version()
        self.assertTrue((self.directory / f"out/GitHunk-{workspace_version}-windows-aarch64-setup.exe").is_file())
        makensis.unlink()
        result = subprocess.run(
            ["bash", str(SCRIPTS / "bundle-windows.sh"), "--bin", str(executable),
             "--out", str(self.directory / "stage"), "--setup-out", str(self.directory / "out"),
             "--require-installer"], env=environment, text=True, capture_output=True,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("makensis", result.stderr)

    def test_macos_bundle_version_is_three_numeric_segments(self):
        fake_bin = self.directory / "bin"
        fake_bin.mkdir()
        cargo = fake_bin / "cargo"
        cargo.write_text(
            '#!/usr/bin/env python3\n'
            'import json\n'
            'print(json.dumps({"packages": [{"name": "githunk", "version": "9.8.7-beta.1+build.5"}]}))\n'
        )
        cargo.chmod(0o755)
        environment = dict(os.environ, PATH=f"{fake_bin}{os.pathsep}{os.environ['PATH']}")
        result = subprocess.run(
            ["bash", str(SCRIPTS / "bundle-macos.sh"), "--bundle-version"],
            env=environment, text=True, capture_output=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "9.8.7")

    def test_windows_release_builds_each_target_before_packaging(self):
        workflow = (ROOT / ".github" / "workflows" / "release.yml").read_text()
        build_job = workflow.split("\n  release:", 1)[0]
        build_step = 'run: cargo build --release --locked --target "${{ matrix.target }}"'
        package_step = "- name: Package Windows"
        self.assertIn(build_step, build_job)
        self.assertLess(build_job.index(build_step), build_job.index(package_step))
        self.assertIn('target/${{ matrix.target }}/release/githunk.exe', build_job)
        arm = re.search(
            r"- key: windows-aarch64\n\s+os: ([^\n]+)\n\s+target: ([^\n]+)",
            build_job,
        )
        self.assertIsNotNone(arm)
        self.assertEqual(arm.group(1).strip(), "windows-11-arm")
        self.assertEqual(arm.group(2).strip(), "aarch64-pc-windows-msvc")

    def test_linux_staging_and_archive(self):
        import struct
        import tarfile
        elf = bytearray(64)
        elf[:4] = b"\x7fELF"
        elf[4] = 2
        elf[5] = 1
        struct.pack_into("<H", elf, 18, 183)
        executable = self.directory / "githunk"
        executable.write_bytes(elf)
        executable.chmod(0o755)
        result = subprocess.run(
            ["bash", str(SCRIPTS / "bundle-linux.sh"), "--bin", str(executable),
             "--out", str(self.directory / "stage"), "--archive-out", str(self.directory / "out")],
            text=True, capture_output=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.directory / "stage/GitHunk/bin/githunk").read_bytes(), bytes(elf))
        self.assertTrue((self.directory / "stage/GitHunk/share/applications/dev.githunk.GitHunk.desktop").is_file())
        self.assertTrue((self.directory / "stage/GitHunk/share/icons/hicolor/512x512/apps/githunk.png").is_file())
        self.assertTrue((self.directory / "stage/GitHunk/install.sh").is_file())
        self.assertTrue((self.directory / "stage/GitHunk/uninstall.sh").is_file())
        workspace_version = read_workspace_version()
        archive = self.directory / f"out/GitHunk-{workspace_version}-linux-aarch64.tar.gz"
        self.assertTrue(archive.is_file())
        with tarfile.open(archive, "r:gz") as tar:
            names = set(tar.getnames())
        self.assertIn("GitHunk/bin/githunk", names)
        self.assertIn("GitHunk/install.sh", names)

    def test_version_comes_from_cargo_and_failures_propagate(self):
        fake_bin = self.directory / "bin"
        fake_bin.mkdir()
        cargo = fake_bin / "cargo"
        scripts = ["bundle-macos.sh", "package-macos.sh", "bundle-windows.sh", "bundle-linux.sh", "bundle-web.sh"]
        cargo.write_text('#!/usr/bin/env python3\nprint(\'{"packages":[{"name":"githunk","version":"9.8.7-beta.1"},{"name":"githunk-web","version":"9.8.7-beta.1"}]}\')\n')
        cargo.chmod(0o755)
        environment = dict(os.environ, PATH=f"{fake_bin}{os.pathsep}{os.environ['PATH']}")
        for script in scripts:
            result = subprocess.run(["bash", str(SCRIPTS / script), "--version"], env=environment, text=True, capture_output=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.strip(), "9.8.7-beta.1")
        cargo.write_text("#!/usr/bin/env python3\nraise SystemExit(42)\n")
        for script in scripts:
            result = subprocess.run(["bash", str(SCRIPTS / script), "--version"], env=environment, capture_output=True)
            self.assertNotEqual(result.returncode, 0, script)
        cargo.write_text('#!/usr/bin/env python3\nprint(\'{"packages":[]}\')\n')
        for script in scripts:
            result = subprocess.run(["bash", str(SCRIPTS / script), "--version"], env=environment, capture_output=True)
            self.assertNotEqual(result.returncode, 0, script)

    def test_release_workflow_packages_linux_web_and_server(self):
        workflow = (ROOT / ".github" / "workflows" / "release.yml").read_text()
        self.assertIn("build-macos:", workflow)
        self.assertIn("build-windows:", workflow)
        self.assertIn("build-linux:", workflow)
        self.assertIn("scripts/bundle-linux.sh", workflow)
        self.assertIn("build-web:", workflow)
        self.assertIn("scripts/bundle-web.sh", workflow)
        self.assertIn("run_quality: true", workflow)
        self.assertIn("build_server: true", workflow)
        self.assertIn("githunk-server", workflow)
        self.assertIn("needs: [prepare, build-web, build-macos, build-windows, build-linux]", workflow)

    def test_nsis_checks_running_process_before_prompt_and_respects_silent(self):
        nsi = (SCRIPTS / "windows" / "githunk.nsi").read_text(encoding="utf-8")
        macro_match = re.search(r"(?ms)!macro EnsureGitHunkClosed\b(.*?)!macroend", nsi)
        self.assertIsNotNone(macro_match)
        macro = macro_match.group(1)
        self.assertIn("tasklist.exe", macro)
        self.assertIn("${IfNot} ${Silent}", macro)
        self.assertNotIn("IfSilent +2", macro)
        self.assertLess(macro.index("tasklist.exe"), macro.index("MessageBox"))
        self.assertIn("IDOK +2", macro)

    def test_bundle_dispatch_and_web_version_helper(self):
        help_res = subprocess.run(
            ["bash", str(SCRIPTS / "bundle.sh"), "--help"],
            text=True,
            capture_output=True,
        )
        self.assertEqual(help_res.returncode, 0, help_res.stderr)

        bogus_res = subprocess.run(
            ["bash", str(SCRIPTS / "bundle.sh"), "bogus-target"],
            text=True,
            capture_output=True,
        )
        self.assertNotEqual(bogus_res.returncode, 0)

        web_ver = subprocess.run(
            ["bash", str(SCRIPTS / "bundle-web.sh"), "--version"],
            text=True,
            capture_output=True,
        )
        self.assertEqual(web_ver.returncode, 0, web_ver.stderr)
        self.assertEqual(web_ver.stdout.strip(), read_workspace_version())


if __name__ == "__main__":
    unittest.main()
