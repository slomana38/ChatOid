"""Create and verify ChatOid distribution archives from explicit file lists."""

import argparse
import hashlib
import os
import subprocess
import struct
import tarfile
import tempfile
import tomllib
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile


ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
STEM = f"chatoid-{VERSION}"
NAMES = {
    "windows": f"{STEM}-windows-x64.zip",
    "windows-setup": f"{STEM}-windows-x64-setup.exe",
    "linux": f"{STEM}-linux-x64.tar.gz",
    "source": f"{STEM}-source.zip",
}
BINARIES = {
    "windows": ("chatoid.exe", "chatoid-agent.exe"),
    "linux": ("chatoid", "chatoid-agent"),
}
DOCS = ("README.md", "LICENSE")


def checksum(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def source_files():
    return sorted(ROOT.glob("src/**/*.rs")) + sorted(ROOT.glob("tests/*.rs")) + [
        ROOT / name
        for name in (*DOCS, "Cargo.toml", "Cargo.lock", "build.rs", ".gitignore", ".gitattributes", "tools/package.py",
                     "tools/windows/WindowsSetup.cs", "tools/windows/Windows-Baslangic.txt",
                     "tools/install-linux.py", "tests/test_linux_installer.py", "assets/icons/chatoid.svg",
                     "assets/icons/chatoid-agent.svg", ".github/workflows/release.yml")
    ]


def check_binary(data, platform):
    if platform == "windows":
        offset = struct.unpack_from("<I", data, 0x3C)[0]
        if data[:2] == b"MZ" and data[offset:offset + 6] == b"PE\0\0\x64\x86":
            return
    elif data[:6] == b"\x7fELF\x02\x01" and data[18:20] == b"\x3e\0":
        return
    raise ValueError(f"Unexpected architecture for {platform}")


def windows_setup(out, binaries):
    if os.name != "nt":
        raise ValueError("Build the Windows setup on Windows")
    compiler = Path(os.environ["WINDIR"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
    if not compiler.is_file():
        raise FileNotFoundError("Windows .NET Framework 4.x C# compiler not found")
    for name in BINARIES["windows"]:
        check_binary((binaries / name).read_bytes(), "windows")

    with tempfile.TemporaryDirectory(prefix="chatoid-setup-") as temp:
        stage = Path(temp)
        metadata = stage / "AssemblyInfo.cs"
        metadata.write_text(
            "using System.Reflection;\n"
            '[assembly: AssemblyProduct("ChatOid")]\n'
            f'[assembly: AssemblyVersion("{VERSION}")]\n'
            f'[assembly: AssemblyFileVersion("{VERSION}")]\n',
            encoding="utf-8",
        )
        command = [
            str(compiler), "/nologo", "/target:winexe", "/platform:x64",
            "/codepage:65001", "/optimize+",
            "/reference:System.Windows.Forms.dll", "/reference:System.Drawing.dll",
            "/reference:System.IO.Compression.dll",
            "/reference:System.IO.Compression.FileSystem.dll",
            "/reference:Microsoft.CSharp.dll",
        ]
        inputs = [str(ROOT / "tools/windows/WindowsSetup.cs"), str(metadata)]
        uninstaller = stage / "ChatOid-Uninstall.exe"
        subprocess.run([*command, "/define:UNINSTALL", f"/out:{uninstaller}", *inputs], check=True)
        payload = stage / "payload.zip"
        with ZipFile(payload, "w", ZIP_DEFLATED) as archive:
            for name in BINARIES["windows"]:
                archive.write(binaries / name, name)
            archive.write(uninstaller, uninstaller.name)
            archive.write(ROOT / "tools/windows/Windows-Baslangic.txt", "Windows-Baslangic.txt")
            archive.write(ROOT / "LICENSE", "LICENSE")
        setup = stage / NAMES["windows-setup"]
        subprocess.run(
            [*command, f"/out:{setup}", f"/resource:{payload},ChatOid.Payload", *inputs],
            check=True,
        )
        destination = out / setup.name
        # Publish the artifact only after compilation succeeds.
        destination.write_bytes(setup.read_bytes())


def package(platform, out, binaries):
    if platform == "windows-setup":
        windows_setup(out, binaries)
        return
    archive = out / NAMES[platform]
    archive_root = NAMES[platform].removesuffix(".zip").removesuffix(".tar.gz")
    if platform == "source":
        with ZipFile(archive, "w", ZIP_DEFLATED) as target:
            for file in source_files():
                target.write(file, f"{archive_root}/{file.relative_to(ROOT).as_posix()}")
        return
    for binary in BINARIES[platform]:
        check_binary((binaries / binary).read_bytes(), platform)
    if platform == "windows":
        with ZipFile(archive, "w", ZIP_DEFLATED) as target:
            for name in DOCS:
                target.write(ROOT / name, f"{archive_root}/{name}")
            for name in BINARIES[platform]:
                target.write(binaries / name, f"{archive_root}/{name}")
    else:
        with tarfile.open(archive, "w:gz") as target:
            for name in DOCS:
                target.add(ROOT / name, f"{archive_root}/{name}")
            for name in BINARIES[platform]:
                entry = target.gettarinfo(str(binaries / name), f"{archive_root}/{name}")
                entry.mode = 0o755
                with (binaries / name).open("rb") as file:
                    target.addfile(entry, file)
            installer = ROOT / "tools/install-linux.py"
            entry = target.gettarinfo(str(installer), f"{archive_root}/install-linux.py")
            entry.mode = 0o755
            with installer.open("rb") as file:
                target.addfile(entry, file)
            for name in ("chatoid.svg", "chatoid-agent.svg"):
                target.add(ROOT / "assets/icons" / name, f"{archive_root}/icons/{name}")


def inspect_archive(platform, path):
    if platform == "windows-setup":
        check_binary(path.read_bytes(), "windows")
        return
    prefix = path.name.removesuffix(".zip").removesuffix(".tar.gz")
    if platform == "source":
        with ZipFile(path) as archive:
            actual = sorted(archive.namelist())
            expected = sorted(f"{prefix}/{file.relative_to(ROOT).as_posix()}" for file in source_files())
            if actual != expected:
                raise ValueError("Unexpected source package contents")
            if any(archive.read(f"{prefix}/{file.relative_to(ROOT).as_posix()}") != file.read_bytes()
                   for file in source_files()):
                raise ValueError("Source package differs from the checkout")
        return
    extra = ("install-linux.py", "icons/chatoid.svg", "icons/chatoid-agent.svg") if platform == "linux" else ()
    expected = sorted(f"{prefix}/{name}" for name in (*DOCS, *BINARIES[platform], *extra))
    if platform == "windows":
        with ZipFile(path) as archive:
            if sorted(archive.namelist()) != expected:
                raise ValueError("Unexpected Windows package contents")
            for name in BINARIES[platform]:
                check_binary(archive.read(f"{prefix}/{name}"), platform)
            for name in DOCS:
                if archive.read(f"{prefix}/{name}") != (ROOT / name).read_bytes():
                    raise ValueError(f"Unexpected Windows copy of {name}")
    else:
        with tarfile.open(path) as archive:
            if sorted(archive.getnames()) != expected or not all(item.isfile() for item in archive):
                raise ValueError("Unexpected Linux package contents")
            for name in BINARIES[platform]:
                entry = archive.getmember(f"{prefix}/{name}")
                if entry.mode & 0o111 == 0:
                    raise ValueError(f"{name} lacks execute permission")
                check_binary(archive.extractfile(entry).read(), platform)
            for name in DOCS:
                if archive.extractfile(f"{prefix}/{name}").read() != (ROOT / name).read_bytes():
                    raise ValueError(f"Unexpected Linux copy of {name}")
            installer = archive.getmember(f"{prefix}/install-linux.py")
            if installer.mode & 0o111 == 0:
                raise ValueError("install-linux.py lacks execute permission")
            if archive.extractfile(installer).read() != (ROOT / "tools/install-linux.py").read_bytes():
                raise ValueError("Unexpected Linux installer")
            for name in ("chatoid.svg", "chatoid-agent.svg"):
                if archive.extractfile(f"{prefix}/icons/{name}").read() != (ROOT / "assets/icons" / name).read_bytes():
                    raise ValueError(f"Unexpected Linux copy of {name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=(*NAMES, "manifest", "verify"))
    parser.add_argument("--out", type=Path, default=ROOT / "dist")
    parser.add_argument("--binaries", type=Path, default=ROOT / "target" / "release")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    manifest = args.out / f"{STEM}-sha256.txt"
    if args.action in NAMES:
        package(args.action, args.out, args.binaries)
        inspect_archive(args.action, args.out / NAMES[args.action])
    elif args.action == "manifest":
        lines = [f"{checksum(args.out / name)}  {name}" for name in NAMES.values() if (args.out / name).is_file()]
        if not lines:
            raise ValueError("No release archives found")
        manifest.write_text("\n".join(lines) + "\n", encoding="utf-8")
    else:
        found = set()
        for line in manifest.read_text(encoding="utf-8").splitlines():
            digest, name = line.split("  ", 1)
            if name in found or name not in NAMES.values() or checksum(args.out / name) != digest:
                raise ValueError(f"Invalid entry for {name}")
            platform = next(key for key, value in NAMES.items() if value == name)
            inspect_archive(platform, args.out / name)
            print(f"Verified {name}")
            found.add(name)
        if not found or found != {name for name in NAMES.values() if (args.out / name).is_file()}:
            raise ValueError("Checksum list does not match the available archives")


if __name__ == "__main__":
    main()
