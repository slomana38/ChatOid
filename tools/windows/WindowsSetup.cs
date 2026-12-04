using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Reflection;
using System.Security.Principal;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

static partial class Setup
{
    const string RegistryPath = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatOid";
    const string Human = "chatoid.exe";
    const string Agent = "chatoid-agent.exe";
    const string DirectoryBinary = "chatoid-directory.exe";
    const string Uninstaller = "ChatOid-Uninstall.exe";
    const string Guide = "Windows-Baslangic.txt";
    static readonly string[] Files = { Human, Agent, DirectoryBinary, Uninstaller, Guide, "LICENSE" };

    static string DefaultDirectory(bool machine)
    {
        return machine
            ? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "ChatOid")
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "ChatOid");
    }

    static RegistryKey RegistryFor(bool machine)
    {
        return machine ? Registry.LocalMachine : Registry.CurrentUser;
    }

    static string InstalledDirectory(bool machine)
    {
        using (var key = RegistryFor(machine).OpenSubKey(RegistryPath))
            return key == null ? null : key.GetValue("InstallLocation") as string;
    }

    static string StartMenu(bool machine)
    {
        return Path.Combine(Environment.GetFolderPath(machine ? Environment.SpecialFolder.CommonPrograms :
            Environment.SpecialFolder.Programs), "ChatOid");
    }

    static string Desktop(bool machine)
    {
        return Environment.GetFolderPath(machine ? Environment.SpecialFolder.CommonDesktopDirectory :
            Environment.SpecialFolder.DesktopDirectory);
    }

    static bool Administrator()
    {
        using (var identity = WindowsIdentity.GetCurrent())
            return new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
    }

    static bool SamePath(string left, string right)
    {
        return String.Equals(left, right, StringComparison.OrdinalIgnoreCase);
    }

    static string ValidateDirectory(string destination, bool machine)
    {
        if (String.IsNullOrWhiteSpace(destination) || !Path.IsPathRooted(destination))
            throw new InvalidOperationException("Tam bir hedef klasör yolu seç.");
        var full = Path.GetFullPath(destination.Trim()).TrimEnd(Path.DirectorySeparatorChar);
        var root = Path.GetPathRoot(full + Path.DirectorySeparatorChar);
        if (root == null || root.Length != 3 || full.Length <= root.Length ||
            new DriveInfo(root).DriveType != DriveType.Fixed)
            throw new InvalidOperationException("Bilgisayarındaki sabit bir sürücüde klasör seç.");
        if (machine && !SamePath(full, DefaultDirectory(true)))
            throw new InvalidOperationException("Tüm kullanıcılar için Program Files içindeki ChatOid klasörü kullanılır.");
        var profiles = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "ChatOid");
        if (!machine && (SamePath(full, profiles) || full.StartsWith(profiles + "\\", StringComparison.OrdinalIgnoreCase) ||
            profiles.StartsWith(full + "\\", StringComparison.OrdinalIgnoreCase) || SamePath(full, DefaultDirectory(true))))
            throw new InvalidOperationException("Uygulama dosyaları için profil klasörlerinden ayrı bir konum seç.");
        for (var current = new DirectoryInfo(full); current != null; current = current.Parent)
        {
            if (current.Exists && (current.Attributes & FileAttributes.ReparsePoint) != 0)
                throw new InvalidOperationException("Kurulum hedefi bir klasör bağlantısı içeriyor.");
        }
        return full;
    }

    static void EnsureClosed()
    {
        foreach (var name in new[] { "chatoid", "chatoid-agent", "chatoid-directory" })
        {
            var processes = Process.GetProcessesByName(name);
            bool running = processes.Length > 0;
            foreach (var process in processes) process.Dispose();
            if (running) throw new InvalidOperationException("Devam etmek için ChatOid, ChatOid Ajan ve OID dizinini kapat.");
        }
    }

    static void Shortcut(string folder, string name, string destination, string file, bool remove)
    {
        var path = Path.Combine(folder, name);
        if (remove && !File.Exists(path)) return;
        Directory.CreateDirectory(folder);
        dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic shortcut = shell.CreateShortcut(path);
        if (remove)
        {
            if (SamePath((string)shortcut.TargetPath, Path.Combine(destination, file))) File.Delete(path);
            return;
        }
        shortcut.TargetPath = Path.Combine(destination, file);
        shortcut.WorkingDirectory = destination;
        shortcut.Save();
    }

    [STAThread]
    static int Main(string[] args)
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        try
        {
#if UNINSTALL
            Uninstall(args);
#else
            if (args.Length == 2 && args[0] == "--verify-latest")
            {
                VerifyLatest(args[1]);
                return 0;
            }
            var machine = args.Length == 2 && args[0] == "--all-users";
            if (machine && !Administrator())
                throw new InvalidOperationException("Tüm kullanıcılar için yönetici onayı gerekiyor.");
            Application.Run(new Wizard(machine, machine ? args[1] : null));
#endif
            return 0;
        }
        catch (Exception error)
        {
            if (args.Length > 0 && args[0] == "--verify-latest") return 1;
            MessageBox.Show(error.Message, "ChatOid", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }

#if UNINSTALL
    static void Uninstall(string[] args)
    {
        if (args.Length == 3 && args[0] == "--remove")
        {
            bool machine = args[1] == "machine";
            var destination = ValidateDirectory(InstalledDirectory(machine), machine);
            try
            {
                using (var parent = Process.GetProcessById(int.Parse(args[2])))
                    if (!parent.WaitForExit(10000)) throw new InvalidOperationException("Kaldırıcı kapatılamadı.");
            }
            catch (ArgumentException) { }
            EnsureClosed();
            foreach (var name in Files)
            {
                var path = Path.Combine(destination, name);
                if (File.Exists(path)) File.Delete(path);
            }
            Shortcut(StartMenu(machine), "ChatOid.lnk", destination, Human, true);
            Shortcut(StartMenu(machine), "ChatOid Ajan.lnk", destination, Agent, true);
            Shortcut(StartMenu(machine), "Başlangıç rehberi.lnk", destination, Guide, true);
            Shortcut(Desktop(machine), "ChatOid.lnk", destination, Human, true);
            Shortcut(Desktop(machine), "ChatOid Ajan.lnk", destination, Agent, true);
            RegistryFor(machine).DeleteSubKeyTree(RegistryPath, false);
            MessageBox.Show("ChatOid kaldırıldı. Hesapların, sohbetlerin ve ayarların saklandı.", "ChatOid",
                MessageBoxButtons.OK, MessageBoxIcon.Information);
            return;
        }
        var current = Path.GetDirectoryName(Application.ExecutablePath);
        bool allUsers = SamePath(current, InstalledDirectory(true));
        if (!allUsers && !SamePath(current, InstalledDirectory(false)))
            throw new InvalidOperationException("Windows’ta Yüklü uygulamalar içinden ChatOid’i kaldır.");
        if (allUsers && !Administrator())
        {
            Process.Start(new ProcessStartInfo(Application.ExecutablePath) { UseShellExecute = true, Verb = "runas" });
            return;
        }
        if (MessageBox.Show("ChatOid uygulamaları kaldırılsın mı? Hesapların, sohbetlerin ve ayarların saklanacak.",
            "ChatOid’i kaldır", MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes)
            return;
        EnsureClosed();
        // Use a protected copy when elevated so the package cannot be replaced from a user-writable temp folder.
        var parentFolder = allUsers ? DefaultDirectory(true) : Path.GetTempPath();
        var copy = Path.Combine(parentFolder, "ChatOid-Uninstall-" + Guid.NewGuid().ToString("N") + ".exe");
        File.Copy(Assembly.GetExecutingAssembly().Location, copy);
        using (var self = Process.GetCurrentProcess())
            Process.Start(copy, "--remove " + (allUsers ? "machine " : "user ") + self.Id);
    }
#else
    static void VerifyLatest(string path)
    {
        var destination = ValidateDirectory(path, false);
        var release = OnlineRelease.Latest(CancellationToken.None).GetAwaiter().GetResult();
        var download = DownloadPath();
        try
        {
            using (var verified = release.Download(download, null, CancellationToken.None).GetAwaiter().GetResult())
                InstallFiles(release, verified, destination, true, true);
        }
        finally { File.Delete(download); }
    }

    static string DownloadPath()
    {
        return Path.Combine(Path.GetTempPath(), "ChatOid-" + Guid.NewGuid().ToString("N") + ".zip");
    }

    static void InstallFiles(OnlineRelease release, Stream payload, string destination, bool human, bool agent)
    {
        Directory.CreateDirectory(destination);
        var stage = Path.Combine(destination, ".setup-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(stage);
        var installed = new List<string>();
        var backups = new List<string>();
        bool preserveBackups = false;
        try
        {
            using (var archive = new ZipArchive(payload, ZipArchiveMode.Read, true))
            {
                var binaries = new List<string>();
                if (human) binaries.Add(Human);
                if (agent) binaries.Add(Agent);
                binaries.Add(DirectoryBinary);
                binaries.Add("LICENSE");
                long expanded = 0;
                foreach (var name in binaries)
                {
                    var entryName = release.ArchiveFolder + "/" + name;
                    var matches = archive.Entries.Where(e => e.FullName == entryName).ToList();
                    if (matches.Count != 1 || matches[0].Length <= 0 || matches[0].Length > 160L * 1024 * 1024)
                        throw new InvalidDataException("Paket dosyası eksik veya geçersiz: " + name);
                    expanded += matches[0].Length;
                }
                if (new DriveInfo(Path.GetPathRoot(destination)).AvailableFreeSpace < expanded + 1024 * 1024)
                    throw new IOException("Hedef sürücüde kurulum için yeterli boş alan yok.");
                foreach (var name in binaries)
                    archive.GetEntry(release.ArchiveFolder + "/" + name).ExtractToFile(Path.Combine(stage, name));
                var installedLicense = File.ReadAllText(Path.Combine(stage, "LICENSE"));
                if (installedLicense.Replace("\r\n", "\n").TrimEnd() != release.License.Replace("\r\n", "\n").TrimEnd())
                    throw new InvalidDataException("Paket lisansı kabul edilen sürümle eşleşmiyor.");
            }
            foreach (var name in new[] { Uninstaller, Guide })
                using (var input = Assembly.GetExecutingAssembly().GetManifestResourceStream("ChatOid." + name))
                using (var output = File.Create(Path.Combine(stage, name)))
                    input.CopyTo(output);

            foreach (var name in Files)
            {
                var source = Path.Combine(stage, name);
                if (!File.Exists(source)) continue;
                var target = Path.Combine(destination, name);
                if (File.Exists(target))
                {
                    File.Move(target, source + ".backup");
                    backups.Add(name);
                }
                File.Move(source, target);
                installed.Add(name);
            }
        }
        catch
        {
            preserveBackups = true;
            foreach (var name in installed) File.Delete(Path.Combine(destination, name));
            foreach (var name in backups)
                File.Move(Path.Combine(stage, name + ".backup"), Path.Combine(destination, name));
            preserveBackups = false;
            throw;
        }
        finally
        {
            if (!preserveBackups) Directory.Delete(stage, true);
        }
    }

    static void Install(OnlineRelease release, Stream archive, string destination, bool machine, bool human, bool agent, bool desktop)
    {
        EnsureClosed();
        destination = ValidateDirectory(destination, machine);
        var previous = InstalledDirectory(machine);
        if (!String.IsNullOrEmpty(previous) && !SamePath(destination, previous))
            throw new InvalidOperationException("Mevcut kurulumu güncellemek için kayıtlı klasörü kullan. Başka bir klasör için önce uygulamayı Windows’tan kaldır.");
        if (SamePath(destination, InstalledDirectory(!machine)))
            throw new InvalidOperationException("Bu klasör diğer kurulum kapsamına ait. Ayrı bir hedef seç.");
        InstallFiles(release, archive, destination, human, agent);
        if (File.Exists(Path.Combine(destination, Human))) Shortcut(StartMenu(machine), "ChatOid.lnk", destination, Human, false);
        if (File.Exists(Path.Combine(destination, Agent))) Shortcut(StartMenu(machine), "ChatOid Ajan.lnk", destination, Agent, false);
        Shortcut(StartMenu(machine), "Başlangıç rehberi.lnk", destination, Guide, false);
        if (desktop)
        {
            if (human) Shortcut(Desktop(machine), "ChatOid.lnk", destination, Human, false);
            if (agent) Shortcut(Desktop(machine), "ChatOid Ajan.lnk", destination, Agent, false);
        }
        using (var key = RegistryFor(machine).CreateSubKey(RegistryPath))
        {
            key.SetValue("DisplayName", "ChatOid");
            key.SetValue("DisplayVersion", release.Version);
            key.SetValue("DisplayIcon", Path.Combine(destination, human ? Human : Agent));
            key.SetValue("InstallLocation", destination);
            key.SetValue("UninstallString", "\"" + Path.Combine(destination, Uninstaller) + "\"");
            key.SetValue("NoModify", 1, RegistryValueKind.DWord);
            key.SetValue("NoRepair", 1, RegistryValueKind.DWord);
        }
    }
#endif
}
