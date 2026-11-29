using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Windows.Forms;
using Microsoft.Win32;

static class Setup
{
    const string RegistryPath = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatOid";
    const string Human = "chatoid.exe";
    const string Agent = "chatoid-agent.exe";
    const string Uninstaller = "ChatOid-Uninstall.exe";
    const string Guide = "Windows-Baslangic.txt";
    static readonly string[] Files = { Human, Agent, Uninstaller, Guide, "LICENSE" };
    static readonly string Destination = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "ChatOid");
    static readonly string StartMenu = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.Programs), "ChatOid");

    [STAThread]
    static int Main(string[] args)
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        try
        {
#if UNINSTALL
            if (args.Length == 2 && args[0] == "--remove")
            {
                int parentId = int.Parse(args[1]);
                try
                {
                    using (var parent = Process.GetProcessById(parentId))
                        if (!parent.WaitForExit(10000))
                            throw new InvalidOperationException("Kaldırma işlemi başlatılamadı.");
                }
                catch (ArgumentException) { }
                EnsureClosed();
                foreach (var name in Files)
                    File.Delete(Path.Combine(Destination, name));
                foreach (var name in new[] { "ChatOid.lnk", "ChatOid Ajan.lnk", "Başlangıç rehberi.lnk" })
                    RemoveShortcut(StartMenu, name);
                foreach (var name in new[] { "ChatOid.lnk", "ChatOid Ajan.lnk" })
                    RemoveShortcut(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), name);
                Registry.CurrentUser.DeleteSubKeyTree(RegistryPath, false);
                MessageBox.Show("ChatOid kaldırıldı. Hesapların ve sohbetlerin saklandı.", "ChatOid",
                    MessageBoxButtons.OK, MessageBoxIcon.Information);
                return 0;
            }
            if (MessageBox.Show("ChatOid uygulamaları ve kısayolları kaldırılsın mı? Hesapların, sohbetlerin ve ayarların saklanacak.",
                "ChatOid’i kaldır", MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes)
                return 0;
            EnsureClosed();
            var copy = Path.Combine(Path.GetTempPath(), "ChatOid-Uninstall-" + Guid.NewGuid() + ".exe");
            File.Copy(Assembly.GetExecutingAssembly().Location, copy);
            using (var self = Process.GetCurrentProcess()) Process.Start(copy, "--remove " + self.Id);
#else
            if (args.Length == 2 && args[0] == "--extract")
            {
                InstallFiles(Path.GetFullPath(args[1]), true, true);
                return 0;
            }
            Application.Run(new Wizard());
#endif
            return 0;
        }
        catch (Exception error)
        {
            if (args.Length > 0 && args[0] == "--extract") return 1;
            MessageBox.Show(error.Message, "ChatOid", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }

    static void EnsureClosed()
    {
        foreach (var name in new[] { "chatoid", "chatoid-agent" })
        {
            var processes = Process.GetProcessesByName(name);
            bool currentSession = false;
            using (var self = Process.GetCurrentProcess())
            {
                foreach (var process in processes)
                    using (process)
                        currentSession |= process.SessionId == self.SessionId;
            }
            if (currentSession)
                throw new InvalidOperationException("Devam etmek için açık ChatOid ve ChatOid Ajan pencerelerini kapat.");
        }
    }

#if !UNINSTALL
    static void InstallFiles(string destination, bool human, bool agent)
    {
        Directory.CreateDirectory(destination);
        var stage = Path.Combine(destination, ".setup-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(stage);
        var installed = new List<string>();
        var backups = new List<string>();
        bool preserveBackups = false;
        try
        {
            using (var payload = Assembly.GetExecutingAssembly().GetManifestResourceStream("ChatOid.Payload"))
            using (var zip = new ZipArchive(payload, ZipArchiveMode.Read))
            {
                foreach (var name in Files)
                {
                    if ((name == Human && !human) || (name == Agent && !agent)) continue;
                    var entry = zip.GetEntry(name);
                    if (entry == null) throw new InvalidDataException("Kurulum dosyası eksik: " + name);
                    entry.ExtractToFile(Path.Combine(stage, name));
                }
            }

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
            // Keep recovery files if antivirus or another process also blocks rollback.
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

    static void Shortcut(string folder, string name, string target)
    {
        Directory.CreateDirectory(folder);
        var shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic shortcut = ((dynamic)shell).CreateShortcut(Path.Combine(folder, name));
        shortcut.TargetPath = Path.Combine(Destination, target);
        shortcut.WorkingDirectory = Destination;
        shortcut.Save();
    }

    static void Install(bool human, bool agent, bool desktop)
    {
        EnsureClosed();
        InstallFiles(Destination, human, agent);
        if (File.Exists(Path.Combine(Destination, Human))) Shortcut(StartMenu, "ChatOid.lnk", Human);
        if (File.Exists(Path.Combine(Destination, Agent))) Shortcut(StartMenu, "ChatOid Ajan.lnk", Agent);
        Shortcut(StartMenu, "Başlangıç rehberi.lnk", Guide);
        if (desktop)
        {
            var desktopPath = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
            if (human) Shortcut(desktopPath, "ChatOid.lnk", Human);
            if (agent) Shortcut(desktopPath, "ChatOid Ajan.lnk", Agent);
        }
        using (var key = Registry.CurrentUser.CreateSubKey(RegistryPath))
        {
            var exe = Path.Combine(Destination, human ? Human : Agent);
            key.SetValue("DisplayName", "ChatOid");
            key.SetValue("DisplayVersion", Assembly.GetExecutingAssembly().GetName().Version.ToString(3));
            key.SetValue("DisplayIcon", exe);
            key.SetValue("InstallLocation", Destination);
            key.SetValue("UninstallString", "\"" + Path.Combine(Destination, Uninstaller) + "\"");
            key.SetValue("NoModify", 1, RegistryValueKind.DWord);
            key.SetValue("NoRepair", 1, RegistryValueKind.DWord);
        }
    }

    sealed class Wizard : Form
    {
        readonly Label step = new Label();
        readonly Label title = new Label();
        readonly Panel body = new Panel();
        readonly Button back = new Button();
        readonly Button next = new Button();
        readonly CheckBox human = new CheckBox();
        readonly CheckBox agent = new CheckBox();
        readonly CheckBox desktop = new CheckBox();
        readonly Color accent = Color.FromArgb(29, 103, 89);
        int page;

        public Wizard()
        {
            Text = "ChatOid Kurulum";
            Font = new Font("Segoe UI", 10);
            ClientSize = new Size(584, 416);
            AutoScaleMode = AutoScaleMode.Dpi;
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            BackColor = Color.FromArgb(246, 249, 248);
            Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            var header = new Panel { BackColor = Color.FromArgb(19, 57, 51), Dock = DockStyle.Top, Height = 112 };
            Controls.Add(header);
            step.SetBounds(28, 20, 520, 23);
            step.ForeColor = Color.FromArgb(181, 229, 216);
            title.SetBounds(26, 48, 534, 48);
            title.ForeColor = Color.White;
            title.Font = new Font("Segoe UI Semibold", 24);
            header.Controls.AddRange(new Control[] { step, title });
            body.SetBounds(28, 130, 528, 223);
            Controls.Add(body);
            back.Text = "Geri";
            back.SetBounds(326, 363, 104, 36);
            back.Click += delegate { ShowPage(page - 1); };
            next.SetBounds(442, 363, 114, 36);
            next.BackColor = accent;
            next.ForeColor = Color.White;
            next.FlatStyle = FlatStyle.Flat;
            next.Click += Advance;
            Controls.AddRange(new Control[] { back, next });
            AcceptButton = next;
            human.Text = "ChatOid · İnsan hesabıyla sohbet et";
            agent.Text = "ChatOid Ajan · Codex’e görev ver";
            desktop.Text = "Masaüstü kısayolları oluştur";
            human.Checked = agent.Checked = true;
            human.CheckedChanged += delegate { next.Enabled = human.Checked || agent.Checked; };
            agent.CheckedChanged += delegate { next.Enabled = human.Checked || agent.Checked; };
            ShowPage(0);
        }

        void TextAt(string text, int y, int height)
        {
            var label = new Label { Text = text, ForeColor = Color.FromArgb(40, 58, 55) };
            label.SetBounds(0, y, 525, height);
            body.Controls.Add(label);
        }

        void AddCheck(CheckBox check, int y)
        {
            check.SetBounds(0, y, 525, 32);
            body.Controls.Add(check);
        }

        void AddLink(string text, string file, int y)
        {
            var link = new LinkLabel { Text = text, AutoSize = true, LinkColor = accent };
            link.Location = new Point(0, y);
            link.LinkClicked += delegate { Process.Start(Path.Combine(Destination, file)); };
            body.Controls.Add(link);
        }

        void ShowPage(int index)
        {
            page = index;
            body.Controls.Clear();
            step.Text = page == 3 ? "CHATOID   /   KURULUM TAMAMLANDI" :
                "CHATOID   /   KURULUM   ·   " + (page + 1) + " / 3";
            back.Visible = page > 0 && page < 3;
            next.Enabled = true;
            next.Text = page == 2 ? "Kur" : page == 3 ? "Bitir" : "İleri";
            switch (page)
            {
                case 0:
                    title.Text = "ChatOid’i kur";
                    TextAt("Sohbetlerin ve ajan görevlerin için Windows uygulamalarını kur.", 10, 50);
                    TextAt("Kurulum bu Windows hesabına yapılır. Güncelleme sırasında hesapların, sohbetlerin ve tercihlerin korunur.", 79, 72);
                    break;
                case 1:
                    title.Text = "Uygulamaları seç";
                    AddCheck(human, 5);
                    AddCheck(agent, 45);
                    AddCheck(desktop, 98);
                    TextAt("Seçtiğin uygulamalar Başlat menüsüne eklenir. Önceden kurulu uygulamalar kullanılabilir kalır.", 149, 70);
                    next.Enabled = human.Checked || agent.Checked;
                    break;
                case 2:
                    title.Text = "Kuruluma hazır";
                    TextAt("Kurulum klasörü\n" + Destination, 3, 57);
                    TextAt("Kurulacak uygulamalar\n" + (human.Checked ? "ChatOid" : "") +
                        (human.Checked && agent.Checked ? " ve " : "") + (agent.Checked ? "ChatOid Ajan" : ""), 64, 55);
                    if (agent.Checked)
                        TextAt("Ajan görevleri için Codex CLI gerekir. Kurulumdan sonra Başlangıç rehberinden bağlantı ve operatör adımlarını izle.", 128, 80);
                    break;
                default:
                    title.Text = "Başlamaya hazırsın";
                    TextAt("Uygulamaları Windows Başlat menüsünden açabilirsin.", 8, 46);
                    AddLink("Windows başlangıç rehberini aç", Guide, 62);
                    if (human.Checked) AddLink("ChatOid’i aç", Human, 100);
                    if (agent.Checked) AddLink("ChatOid Ajan’ı aç", Agent, 138);
                    break;
            }
        }

        void Advance(object sender, EventArgs e)
        {
            if (page == 3) { Close(); return; }
            if (page != 2) { ShowPage(page + 1); return; }
            try
            {
                UseWaitCursor = true;
                back.Enabled = next.Enabled = false;
                Install(human.Checked, agent.Checked, desktop.Checked);
                ShowPage(3);
            }
            catch (Exception error)
            {
                MessageBox.Show(this, error.Message, "Kurulum tamamlanamadı", MessageBoxButtons.OK, MessageBoxIcon.Error);
                next.Enabled = true;
            }
            finally { UseWaitCursor = false; back.Enabled = true; }
        }
    }
#else
    static void RemoveShortcut(string folder, string name)
    {
        var path = Path.Combine(folder, name);
        if (!File.Exists(path)) return;
        var shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic shortcut = ((dynamic)shell).CreateShortcut(path);
        if (String.Equals(Path.GetDirectoryName((string)shortcut.TargetPath), Destination, StringComparison.OrdinalIgnoreCase))
            File.Delete(path);
    }
#endif
}
