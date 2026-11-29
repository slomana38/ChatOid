using System;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;

internal sealed class OnlineRelease
{
    const string Repository = "slomana38/ChatOid";
    const long MaximumArchive = 256L * 1024 * 1024;
    static readonly HttpClient Client = CreateClient();

    public readonly string Version;
    public readonly string ArchiveName;
    public readonly string License;
    public readonly long DownloadBytes;
    readonly string downloadUrl;
    readonly string checksum;

    public string ArchiveFolder { get { return Path.GetFileNameWithoutExtension(ArchiveName); } }

    OnlineRelease(string version, Asset archive, string digest, string license)
    {
        Version = version;
        ArchiveName = archive.name;
        DownloadBytes = archive.size;
        downloadUrl = archive.browser_download_url;
        checksum = digest;
        License = license;
    }

    static HttpClient CreateClient()
    {
        ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
        var client = new HttpClient();
        client.Timeout = Timeout.InfiniteTimeSpan;
        client.DefaultRequestHeaders.UserAgent.ParseAdd("ChatOid-Windows-Setup/1");
        return client;
    }

    public static async Task<OnlineRelease> Latest(CancellationToken cancellation)
    {
        using (var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellation))
        {
            timeout.CancelAfter(TimeSpan.FromSeconds(35));
            var ct = timeout.Token;
            var source = await ReadText("https://api.github.com/repos/" + Repository + "/releases/latest", 2 * 1024 * 1024, ct);
            var release = new JavaScriptSerializer().Deserialize<Release>(source);
            if (release == null || release.draft || release.prerelease || release.assets == null ||
                !Regex.IsMatch(release.tag_name ?? "", @"\Av[0-9]{1,5}\.[0-9]{1,5}\.[0-9]{1,5}\z"))
                throw new InvalidDataException("GitHub geçerli bir kararlı ChatOid sürümü bildirmedi.");

            var version = release.tag_name.Substring(1);
            var stem = "chatoid-" + version;
            var archive = RequireAsset(release, stem + "-windows-x64.zip", MaximumArchive);
            var manifest = RequireAsset(release, stem + "-sha256.txt", 64 * 1024);
            var hashes = await ReadText(manifest.browser_download_url, 64 * 1024, ct);
            var matches = Regex.Matches(hashes, @"(?m)^([0-9a-fA-F]{64})  " + Regex.Escape(archive.name) + @"\r?$");
            if (matches.Count != 1)
                throw new InvalidDataException("Windows paketinin SHA-256 kaydı bulunamadı.");
            var digest = matches[0].Groups[1].Value.ToLowerInvariant();
            if (!String.IsNullOrEmpty(archive.digest) && archive.digest != "sha256:" + digest)
                throw new InvalidDataException("GitHub ve paket sağlama toplamları eşleşmiyor.");

            var license = await ReadText("https://raw.githubusercontent.com/" + Repository +
                "/" + release.tag_name + "/LICENSE", 64 * 1024, ct);
            if (String.IsNullOrWhiteSpace(license))
                throw new InvalidDataException("Sürümün lisansı okunamadı.");
            return new OnlineRelease(version, archive, digest, license);
        }
    }

    static Asset RequireAsset(Release release, string name, long limit)
    {
        string expected = "https://github.com/" + Repository + "/releases/download/" + release.tag_name + "/" + name;
        var matches = release.assets.Where(item => item.name == name && item.state == "uploaded").ToList();
        if (matches.Count != 1 || matches[0].browser_download_url != expected || matches[0].size <= 0 ||
            matches[0].size > limit)
            throw new InvalidDataException("Son kararlı GitHub sürümünde Windows kurulum dosyası eksik: " + name);
        return matches[0];
    }

    static async Task<string> ReadText(string url, int limit, CancellationToken token)
    {
        using (var stream = new MemoryStream())
        {
            await Transfer(url, stream, limit, null, token);
            using (var reader = new StreamReader(stream, new UTF8Encoding(false, true), true, 1024, true))
            {
                stream.Position = 0;
                return reader.ReadToEnd();
            }
        }
    }

    static async Task<long> Transfer(string url, Stream output, long limit, IProgress<int> progress,
        CancellationToken token)
    {
        using (var response = await Client.GetAsync(url, HttpCompletionOption.ResponseHeadersRead, token))
        {
            response.EnsureSuccessStatusCode();
            if (response.RequestMessage.RequestUri.Scheme != Uri.UriSchemeHttps ||
                response.Content.Headers.ContentLength.GetValueOrDefault() > limit)
                throw new InvalidDataException("Geçersiz indirme yanıtı.");
            using (var input = await response.Content.ReadAsStreamAsync())
            {
                var buffer = new byte[64 * 1024];
                long total = 0;
                int read;
                while ((read = await input.ReadAsync(buffer, 0, buffer.Length, token)) != 0)
                {
                    total += read;
                    if (total > limit) throw new InvalidDataException("İndirme beklenen boyutu aştı.");
                    await output.WriteAsync(buffer, 0, read, token);
                    if (progress != null) progress.Report((int)(total * 100 / limit));
                }
                return total;
            }
        }
    }

    public async Task<FileStream> Download(string path, IProgress<int> progress, CancellationToken cancellation)
    {
        using (var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellation))
        {
            timeout.CancelAfter(TimeSpan.FromMinutes(5));
            var file = new FileStream(path, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None, 64 * 1024, true);
            try
            {
                var bytes = await Transfer(downloadUrl, file, DownloadBytes, progress, timeout.Token);
                if (bytes != DownloadBytes) throw new InvalidDataException("Windows indirmesi tamamlanamadı.");
                file.Position = 0;
                using (var sha = SHA256.Create())
                {
                    var actual = BitConverter.ToString(sha.ComputeHash(file)).Replace("-", "").ToLowerInvariant();
                    if (actual != checksum)
                        throw new InvalidDataException("Windows paketi doğrulanamadı. Dosya kurulmadı.");
                }
                file.Position = 0;
                return file;
            }
            catch
            {
                file.Dispose();
                throw;
            }
        }
    }

    public sealed class Release
    {
        public string tag_name { get; set; }
        public bool draft { get; set; }
        public bool prerelease { get; set; }
        public Asset[] assets { get; set; }
    }

    public sealed class Asset
    {
        public string name { get; set; }
        public string state { get; set; }
        public long size { get; set; }
        public string digest { get; set; }
        public string browser_download_url { get; set; }
    }
}
