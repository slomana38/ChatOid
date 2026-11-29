#if !UNINSTALL
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows.Forms;

static partial class Setup
{
    sealed class Wizard : Form
    {
        enum Page { License, Scope, Components, Destination, Progress, Done }

        readonly bool machine;
        readonly string acceptedVersion;
        readonly Color accent = Color.FromArgb(25, 112, 98);
        readonly Panel content = new Panel();
        readonly Label title = new Label();
        readonly Label subtitle = new Label();
        readonly Label version = new Label();
        readonly Button back = new Button { Text = "Geri" };
        readonly Button next = new Button();
        readonly Button cancel = new Button { Text = "Vazgeç" };
        readonly RadioButton userScope = new RadioButton { Text = "Yalnızca benim için", Checked = true };
        readonly RadioButton machineScope = new RadioButton { Text = "Bu bilgisayarı kullanan herkes için" };
        readonly CheckBox human = new CheckBox { Text = "ChatOid · İnsan hesabıyla sohbet", Checked = true };
        readonly CheckBox agent = new CheckBox { Text = "ChatOid Ajan · Codex bağlantısı", Checked = true };
        readonly CheckBox desktop = new CheckBox { Text = "Masaüstü kısayolu oluştur" };
        readonly TextBox folder = new TextBox();
        readonly Label disk = new Label();
        readonly CancellationTokenSource lifetime = new CancellationTokenSource();
        OnlineRelease release;
        string lookupError;
        readonly Image adminShield = new Bitmap(SystemIcons.Shield.ToBitmap(), new Size(16, 16));
        Page page;
        bool busy;
        bool writing;
        string destination;

        public Wizard(bool machine, string acceptedVersion)
        {
            this.machine = machine;
            this.acceptedVersion = acceptedVersion;
            Text = "ChatOid Kurulumu";
            Font = new Font("Segoe UI", 10);
            ClientSize = new Size(620, 465);
            AutoScaleMode = AutoScaleMode.Dpi;
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            BackColor = Color.FromArgb(245, 247, 246);

            var header = new Panel { BackColor = Color.White, Dock = DockStyle.Top, Height = 93 };
            header.Controls.Add(new Panel { BackColor = accent, Dock = DockStyle.Left, Width = 5 });
            title.Font = new Font("Segoe UI Semibold", 16);
            title.SetBounds(25, 16, 510, 32);
            subtitle.SetBounds(27, 51, 505, 35);
            var mark = new PictureBox { Location = new Point(547, 20), Size = new Size(48, 48), SizeMode = PictureBoxSizeMode.CenterImage };
            mark.Image = Icon.ToBitmap();
            header.Controls.AddRange(new Control[] { title, subtitle, mark });
            Controls.Add(header);
            content.SetBounds(27, 110, 568, 279);
            Controls.Add(content);
            var divider = new Panel { BackColor = Color.FromArgb(206, 217, 214) };
            divider.SetBounds(0, 400, 620, 1);
            Controls.Add(divider);
            version.ForeColor = Color.FromArgb(76, 95, 91);
            version.SetBounds(27, 419, 230, 29);
            Controls.Add(version);

            back.SetBounds(268, 416, 104, 33);
            next.SetBounds(383, 416, 112, 33);
            cancel.SetBounds(506, 416, 89, 33);
            next.BackColor = accent;
            next.ForeColor = Color.White;
            next.FlatStyle = FlatStyle.Flat;
            next.TextImageRelation = TextImageRelation.ImageBeforeText;
            back.Click += delegate { ShowPage((Page)((int)page - 1)); };
            next.Click += Advance;
            cancel.Click += delegate { Close(); };
            Controls.AddRange(new Control[] { back, next, cancel });
            AcceptButton = next;
            CancelButton = cancel;
            human.CheckedChanged += delegate { RefreshControls(); };
            agent.CheckedChanged += delegate { RefreshControls(); };
            userScope.CheckedChanged += delegate { RefreshControls(); };
            machineScope.CheckedChanged += delegate { RefreshControls(); };
            folder.TextChanged += delegate { UpdateDisk(); };
            FormClosing += delegate(object sender, FormClosingEventArgs e) {
                if (writing) { e.Cancel = true; return; }
                lifetime.Cancel();
            };
            Shown += delegate { RefreshRelease(); };
            ShowPage(Page.License);
        }

        async void RefreshRelease()
        {
            busy = true;
            lookupError = null;
            ShowPage(Page.License);
            try
            {
                release = await OnlineRelease.Latest(lifetime.Token);
                if (IsDisposed) return;
                busy = false;
                if (machine && acceptedVersion == release.Version)
                {
                    SelectDestination();
                    ShowPage(Page.Components);
                }
                else ShowPage(Page.License);
            }
            catch (Exception error)
            {
                if (IsDisposed || lifetime.IsCancellationRequested) return;
                busy = false;
                lookupError = error is InvalidDataException ? error.Message : null;
                release = null;
                ShowPage(Page.License);
            }
        }

        void Add(Control control, int x, int y, int width, int height)
        {
            control.SetBounds(x, y, width, height);
            content.Controls.Add(control);
        }

        void TextAt(string text, int y, int height)
        {
            Add(new Label { Text = text, ForeColor = Color.FromArgb(45, 58, 55) }, 0, y, 565, height);
        }

        void OpenFile(string text, string name, int y)
        {
            var link = new LinkLabel { Text = text, LinkColor = accent, AutoSize = true };
            link.LinkClicked += delegate { Process.Start(Path.Combine(destination, name)); };
            Add(link, 0, y, 490, 24);
        }

        void ShowPage(Page current)
        {
            page = current;
            foreach (var old in new System.Collections.Generic.List<Control>(content.Controls.Cast<Control>()))
            {
                content.Controls.Remove(old);
                if (old != userScope && old != machineScope && old != human && old != agent &&
                    old != desktop && old != folder && old != disk) old.Dispose();
            }
            version.Text = release == null ? "ChatOid · Windows x64" : "ChatOid " + release.Version + " · Windows x64";
            back.Visible = current > Page.License && current < Page.Progress;
            cancel.Visible = current != Page.Done;
            switch (current)
            {
                case Page.License:
                    title.Text = "Lisans sözleşmesi";
                    subtitle.Text = "Kurulumdan önce ChatOid lisansını oku.";
                    if (release == null)
                        TextAt(busy
                            ? "GitHub’daki son kararlı sürüm aranıyor…"
                            : lookupError ?? "Son kararlı sürüm veya lisansı yüklenemedi. İnternet bağlantısını kontrol edip yeniden dene.", 10, 62);
                    else
                    {
                        var license = new TextBox { Multiline = true, ReadOnly = true,
                            ScrollBars = ScrollBars.Vertical, BackColor = Color.White,
                            Text = release.License.Replace("\r\n", "\n").Replace("\n", Environment.NewLine) };
                        Add(license, 0, 0, 565, 213);
                        TextAt("Devam etmek için lisansı kabul et. Metinde ilerlemek için Page Down tuşunu kullanabilirsin.", 229, 49);
                    }
                    break;
                case Page.Scope:
                    title.Text = "Kurulum kapsamı";
                    subtitle.Text = "ChatOid’i kimler kullanacak?";
                    Add(userScope, 6, 9, 560, 34);
                    Add(machineScope, 6, 51, 560, 34);
                    userScope.Enabled = !machine;
                    machineScope.Checked = machine || machineScope.Checked;
                    TextAt("Tüm kullanıcılar için kurulum Windows yönetici onayı ister. Her hesabın ChatOid verileri kendi profilinde saklanır.", 101, 59);
                    var currentUser = DetectedDirectory(false);
                    var allUsers = DetectedDirectory(true);
                    if (currentUser != null) TextAt("Bu hesapta yeniden yükleme veya güncelleme\n" + currentUser, 165, 55);
                    if (allUsers != null) TextAt("Ortak kurulumda yeniden yükleme veya güncelleme\n" + allUsers, 225, 54);
                    break;
                case Page.Components:
                    title.Text = "Uygulamaları seç";
                    subtitle.Text = "Kullanmak istediğin uygulamaları işaretle.";
                    Add(human, 0, 0, 565, 34);
                    Add(agent, 0, 42, 565, 34);
                    Add(desktop, 0, 91, 565, 34);
                    TextAt("Uygulamalar Başlat menüsüne eklenir. Ajan görevleri için Codex CLI’a ayrıca giriş yapabilirsin.", 147, 67);
                    break;
                case Page.Destination:
                    title.Text = "Hedef klasör";
                    subtitle.Text = "Uygulama dosyalarının nereye kurulacağını kontrol et.";
                    var previous = InstalledDirectory(machine);
                    folder.ReadOnly = machine || !String.IsNullOrEmpty(previous);
                    TextAt(SamePath(folder.Text, DetectedDirectory(machine))
                        ? "Mevcut kurulum güncellenecek. Hesapların, sohbetlerin ve ayarların korunacak."
                        : machine ? "Ortak kurulum için Program Files içindeki ChatOid klasörü kullanılır."
                        : "Bu konumu kullanabilir veya Gözat ile başka bir klasör seçebilirsin.", 2, 68);
                    TextAt("Kurulum klasörü", 102, 27);
                    Add(folder, 0, 130, 434, 31);
                    var browse = new Button { Text = "Gözat…", Enabled = !folder.ReadOnly };
                    browse.Click += delegate {
                        using (var picker = new FolderBrowserDialog { Description = "ChatOid için hedef klasörü seç",
                            SelectedPath = folder.Text })
                            if (picker.ShowDialog(this) == DialogResult.OK) folder.Text = picker.SelectedPath;
                    };
                    Add(browse, 447, 128, 118, 34);
                    Add(disk, 0, 186, 565, 83);
                    UpdateDisk();
                    break;
                case Page.Progress:
                    title.Text = "ChatOid kuruluyor";
                    subtitle.Text = "Paket GitHub’dan indiriliyor ve doğrulanıyor.";
                    break;
                case Page.Done:
                    title.Text = "Kurulum tamamlandı";
                    subtitle.Text = "ChatOid " + release.Version + " kullanıma hazır.";
                    TextAt("ChatOid’i Windows Başlat menüsünden açabilirsin.", 2, 41);
                    if (!machine)
                    {
                        OpenFile("Başlangıç rehberini aç", Guide, 63);
                        if (File.Exists(Path.Combine(destination, Human))) OpenFile("ChatOid’i aç", Human, 106);
                        if (File.Exists(Path.Combine(destination, Agent))) OpenFile("ChatOid Ajan’ı aç", Agent, 149);
                    }
                    break;
            }
            RefreshControls();
        }

        void RefreshControls()
        {
            back.Enabled = !busy;
            next.Enabled = !busy && (page != Page.Components || human.Checked || agent.Checked);
            cancel.Enabled = !writing;
            next.Image = page == Page.Scope && machineScope.Checked && !machine ? adminShield : null;
            next.Text = page == Page.License ? (release == null ? "Yeniden dene" : "Kabul ediyorum")
                : page == Page.Destination ? "Kur" : page == Page.Done ? "Bitir" : "İleri";
        }

        static string DetectedDirectory(bool shared)
        {
            var location = InstalledDirectory(shared) ?? DefaultDirectory(shared);
            return File.Exists(Path.Combine(location, Human)) || File.Exists(Path.Combine(location, Agent))
                ? location : null;
        }

        void SelectDestination()
        {
            folder.Text = InstalledDirectory(machine) ?? DefaultDirectory(machine);
            human.Enabled = !File.Exists(Path.Combine(folder.Text, Human));
            agent.Enabled = !File.Exists(Path.Combine(folder.Text, Agent));
            if (!human.Enabled) human.Checked = true;
            if (!agent.Enabled) agent.Checked = true;
        }

        void UpdateDisk()
        {
            if (page != Page.Destination || release == null) return;
            string available;
            try
            {
                var path = ValidateDirectory(folder.Text, machine);
                available = FormatSize(new DriveInfo(Path.GetPathRoot(path)).AvailableFreeSpace);
            }
            catch { available = "Hedef klasör doğrulanamadı"; }
            disk.Text = "İndirilecek paket: " + FormatSize(release.DownloadBytes) +
                "\nÖnerilen boş alan: " + FormatSize(release.DownloadBytes * 4) +
                "\nKullanılabilir: " + available;
        }

        static string FormatSize(long bytes)
        {
            return bytes >= 1024L * 1024 * 1024
                ? (bytes / (1024d * 1024 * 1024)).ToString("0.0") + " GB"
                : (bytes / (1024d * 1024)).ToString("0.0") + " MB";
        }

        async void Advance(object sender, EventArgs args)
        {
            if (busy) return;
            if (page == Page.Done) { Close(); return; }
            if (page == Page.License && release == null) { RefreshRelease(); return; }
            if (page == Page.Scope && machineScope.Checked && !machine)
            {
                try
                {
                    var elevated = Process.Start(new ProcessStartInfo(Application.ExecutablePath, "--all-users " + release.Version)
                        { Verb = "runas", UseShellExecute = true });
                    if (elevated != null) { elevated.Dispose(); Close(); }
                }
                catch (Win32Exception error)
                {
                    if (error.NativeErrorCode != 1223) MessageBox.Show(this, error.Message, "ChatOid", MessageBoxButtons.OK);
                }
                return;
            }
            if (page != Page.Destination)
            {
                if (page == Page.Scope) SelectDestination();
                ShowPage((Page)((int)page + 1));
                return;
            }

            string archive = null;
            try
            {
                destination = ValidateDirectory(folder.Text, machine);
                EnsureClosed();
                busy = true;
                ShowPage(Page.Progress);
                var bar = new ProgressBar { Style = ProgressBarStyle.Marquee };
                Add(bar, 0, 61, 565, 20);
                var status = new Label { Text = "Son sürüm tekrar kontrol ediliyor…" };
                Add(status, 0, 18, 565, 35);
                var current = await OnlineRelease.Latest(lifetime.Token);
                if (IsDisposed) return;
                if (current.Version != release.Version || current.License != release.License)
                {
                    release = current;
                    busy = false;
                    ShowPage(Page.License);
                    MessageBox.Show(this, "Yeni bir sürüm bulundu. Devam etmeden önce lisansını incele.", "ChatOid",
                        MessageBoxButtons.OK, MessageBoxIcon.Information);
                    return;
                }
                release = current;
                archive = DownloadPath();
                bar.Style = ProgressBarStyle.Continuous;
                status.Text = "Paket indiriliyor…";
                var progress = new Progress<int>(value => {
                    if (!bar.IsDisposed) bar.Value = Math.Max(0, Math.Min(100, value));
                });
                using (var verified = await release.Download(archive, progress, lifetime.Token))
                {
                    if (IsDisposed || lifetime.IsCancellationRequested) return;
                    writing = true;
                    RefreshControls();
                    status.Text = "Doğrulandı. Uygulamalar kuruluyor…";
                    var installHuman = human.Checked || File.Exists(Path.Combine(destination, Human));
                    var installAgent = agent.Checked || File.Exists(Path.Combine(destination, Agent));
                    var installDesktop = desktop.Checked;
                    await System.Threading.Tasks.Task.Run(() =>
                        Install(release, verified, destination, machine, installHuman, installAgent, installDesktop));
                }
                writing = busy = false;
                ShowPage(Page.Done);
            }
            catch (Exception error)
            {
                if (IsDisposed || lifetime.IsCancellationRequested) return;
                writing = busy = false;
                ShowPage(Page.Destination);
                MessageBox.Show(this, error.Message, "Kurulum tamamlanamadı", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
            finally
            {
                if (archive != null)
                    try { File.Delete(archive); } catch (IOException) { } catch (UnauthorizedAccessException) { }
            }
        }
    }
}
#endif
