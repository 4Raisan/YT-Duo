// Single-download launcher. Uses inherited user-cache permissions rather than
// PyInstaller's restricted one-file temporary-directory security descriptor.
using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Security.Cryptography;
using System.Threading;
using System.Runtime.InteropServices;
using System.Windows.Forms;

[assembly: AssemblyTitle("YT-Duo")]
[assembly: AssemblyDescription("Download YouTube videos in the best available quality.")]
[assembly: AssemblyProduct("YT-Duo")]
[assembly: AssemblyCompany("4Raisan")]

class Launcher {
    static void WaitForProcess(int id) {
        if (id <= 0) return;
        try {
            using (Process process = Process.GetProcessById(id)) {
                if (!process.WaitForExit(60000))
                    throw new IOException("Close the old YT-Duo windows and try again.");
            }
        } catch (ArgumentException) { } // Already exited.
    }

    static int ApplyUpdate(string[] args) {
        string target = Path.GetFullPath(args[1]);
        string source = Assembly.GetExecutingAssembly().Location;
        if (!target.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ||
            !File.Exists(target) || String.Equals(target, source, StringComparison.OrdinalIgnoreCase))
            throw new IOException("Invalid update destination.");
        WaitForProcess(Int32.Parse(args[2]));
        WaitForProcess(Int32.Parse(args[3]));
        string backup = target + ".previous";
        if (File.Exists(backup))
            throw new IOException("A previous update backup exists: " + backup);
        string stage = target + ".update-" + Guid.NewGuid().ToString("N");
        string copy = source + ".copy";
        try {
            File.Copy(source, copy);
            // Move on the same volume preserves the normal downloaded file's identity.
            // Cross-volume copies use a same-folder stage for atomic replacement.
            if (Path.GetPathRoot(copy) == Path.GetPathRoot(stage)) File.Move(copy, stage);
            else { File.Copy(copy, stage); File.Delete(copy); }
            File.Replace(stage, target, backup);
            try {
                ProcessStartInfo start = new ProcessStartInfo(target);
                start.UseShellExecute = false;
                start.WorkingDirectory = Path.GetDirectoryName(target);
                start.EnvironmentVariables.Remove("YTDUO_LAUNCHER_PID");
                start.EnvironmentVariables["YTDUO_UPDATE_STAGE"] = source;
                start.EnvironmentVariables["YTDUO_UPDATE_HELPER_PID"] = Process.GetCurrentProcess().Id.ToString();
                using (Process child = Process.Start(start)) { }
            } catch {
                File.Replace(backup, target, null);
                throw;
            }
            File.Delete(backup);
            return 0;
        } finally {
            if (File.Exists(stage)) File.Delete(stage);
            if (File.Exists(copy)) File.Delete(copy);
            // The new launcher removes the staged EXE after this process exits.
        }
    }

    static void CleanupUpdateStage() {
        string source = Environment.GetEnvironmentVariable("YTDUO_UPDATE_STAGE");
        string pid = Environment.GetEnvironmentVariable("YTDUO_UPDATE_HELPER_PID");
        Environment.SetEnvironmentVariable("YTDUO_UPDATE_STAGE", null);
        Environment.SetEnvironmentVariable("YTDUO_UPDATE_HELPER_PID", null);
        if (String.IsNullOrEmpty(source)) return;
        try {
            source = Path.GetFullPath(source);
            DirectoryInfo folder = new DirectoryInfo(Path.GetDirectoryName(source));
            string temp = Path.GetFullPath(Path.GetTempPath()).TrimEnd(Path.DirectorySeparatorChar);
            if (folder.Parent == null || !String.Equals(folder.Parent.FullName, temp, StringComparison.OrdinalIgnoreCase) ||
                !folder.Name.StartsWith("ytduo-update-", StringComparison.Ordinal) ||
                (folder.Attributes & FileAttributes.ReparsePoint) != 0 ||
                !System.Text.RegularExpressions.Regex.IsMatch(Path.GetFileName(source), @"^YT-Duo-\d+\.\d+\.\d+-Portable\.exe$") ||
                (File.GetAttributes(source) & FileAttributes.ReparsePoint) != 0) return;
            int helper;
            if (!Int32.TryParse(pid, out helper) || helper == Process.GetCurrentProcess().Id) return;
            WaitForProcess(helper);
            File.Delete(source);
            if (Directory.GetFileSystemEntries(folder.FullName).Length == 0) Directory.Delete(folder.FullName);
        } catch (IOException) {} catch (UnauthorizedAccessException) {} catch (ArgumentException) {}
    }
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool CreateDecompressor(uint algorithm, IntPtr allocator, out IntPtr handle);
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool Decompress(IntPtr handle, byte[] input, UIntPtr inputSize,
        [Out] byte[] output, UIntPtr outputSize, out UIntPtr used);
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    [DllImport("cabinet.dll")]
    static extern bool CloseDecompressor(IntPtr handle);

    static byte[] ExpandPayload(byte[] input) {
        IntPtr handle;
        if (!CreateDecompressor(5, IntPtr.Zero, out handle))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        try {
            UIntPtr size;
            if (Decompress(handle, input, (UIntPtr)input.Length, null, UIntPtr.Zero, out size) ||
                Marshal.GetLastWin32Error() != 122 || size.ToUInt64() == 0 ||
                size.ToUInt64() > 1024UL * 1024 * 1024)
                throw new InvalidDataException("Invalid compressed application payload.");
            byte[] output = new byte[(int)size.ToUInt64()];
            UIntPtr used;
            if (!Decompress(handle, input, (UIntPtr)input.Length, output, (UIntPtr)output.Length, out used) ||
                used.ToUInt64() != (ulong)output.Length)
                throw new InvalidDataException("Could not decompress the application payload.");
            return output;
        } finally { CloseDecompressor(handle); }
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool SetDllDirectory(string path);

    static string CacheRoot() {
        string isolated = Environment.GetEnvironmentVariable("YTDUO_RUNTIME_ROOT");
        if (!String.IsNullOrWhiteSpace(isolated)) {
            string location = Path.GetFullPath(isolated);
            Directory.CreateDirectory(location);
            return location;
        }
        string[] roots = { Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                           Environment.GetEnvironmentVariable("TEMP"),
                           Environment.GetEnvironmentVariable("TMP") };
        foreach (string root in roots) {
            if (String.IsNullOrWhiteSpace(root)) continue;
            try {
                string cache = Path.Combine(root, "YT-Duo", "runtime");
                Directory.CreateDirectory(cache);
                string probe = Path.Combine(cache, "write-" + Guid.NewGuid().ToString("N"));
                using (File.Create(probe)) {}
                File.Delete(probe);
                return cache;
            } catch (UnauthorizedAccessException) {} catch (IOException) {}
        }
        throw new IOException("Cannot create the runtime cache in your user profile or temporary folder. Check that those folders are writable.");
    }

    static byte[] Resource(string name) {
        using (Stream input = Assembly.GetExecutingAssembly().GetManifestResourceStream(name))
        using (MemoryStream data = new MemoryStream()) { input.CopyTo(data); return data.ToArray(); }
    }

    static string Digest(byte[] data) {
        using (SHA256 hash = SHA256.Create())
            return BitConverter.ToString(hash.ComputeHash(data)).Replace("-", "").ToLowerInvariant();
    }

    static string PrepareShell(string cache) {
        byte[] data = Resource("shell.exe");
        string folder = Path.Combine(cache, "shell", Digest(data));
        Directory.CreateDirectory(folder);
        string target = Path.Combine(folder, "YT-Duo-Shell.exe");
        if (!File.Exists(target)) {
            string stage = target + "." + Guid.NewGuid().ToString("N");
            File.WriteAllBytes(stage, data);
            try { File.Move(stage, target); }
            catch (IOException) { if (!File.Exists(target)) throw; File.Delete(stage); }
        }
        return target;
    }

    static bool RegularPath(string path, bool directory) {
        if (directory ? !Directory.Exists(path) : !File.Exists(path)) return false;
        return (File.GetAttributes(path) & FileAttributes.ReparsePoint) == 0;
    }

    static bool RuntimeReady(string root) {
#if NATIVE_DESKTOP
        string worker = Path.Combine(root, "worker");
        if (!RegularPath(worker, true) || !RegularPath(Path.Combine(worker, "ytduo-worker.exe"), false))
            return false;
        string internalDir = Path.Combine(worker, "_internal");
#else
        string internalDir = Path.Combine(root, "_internal");
#endif
        string tools = Path.Combine(internalDir, "tools");
        return RegularPath(root, true) && RegularPath(internalDir, true) &&
            RegularPath(tools, true) && RegularPath(Path.Combine(root, "YT-Duo.exe"), false) &&
            RegularPath(Path.Combine(internalDir, "base_library.zip"), false) &&
            RegularPath(Path.Combine(tools, "ffmpeg.exe"), false) &&
            RegularPath(Path.Combine(tools, "ffprobe.exe"), false) &&
            RegularPath(Path.Combine(tools, "deno.exe"), false);
    }

    static string PreserveDamagedRuntime(string target) {
        if (!Directory.Exists(target)) return null;
        if (!RegularPath(target, true))
            throw new IOException("The runtime folder is redirected. Use a different cache or restore the folder.");
        string lease = Path.Combine(target, "in-use.lock");
        string backup = target + ".preserved-" + Guid.NewGuid().ToString("N");
        try {
            if (File.Exists(lease)) {
                if (!RegularPath(lease, false)) throw new IOException("The runtime lease is redirected.");
                using (new FileStream(lease, FileMode.Open, FileAccess.ReadWrite, FileShare.None)) {}
            }
            Directory.Move(target, backup);
        } catch (IOException error) {
            throw new IOException("Cannot move the damaged runtime. Close all YT-Duo windows and Explorer windows in the cache, then retry. " + error.Message, error);
        }
        return backup;
    }

    [STAThread]
    static int Main(string[] args) {
        try {
            // A frozen Python parent may pass its private DLL search directory.
            // Reset only this helper process before replacement or relaunch.
            SetDllDirectory(null);
#if !NATIVE_DESKTOP
            if (args.Length == 4 && args[0] == "--apply-update") return ApplyUpdate(args);
            CleanupUpdateStage();
#endif
            string cache = CacheRoot();
#if !NATIVE_DESKTOP
            string shellHelper = PrepareShell(cache);
            if (args.Length == 2 && (args[0] == "--open-folder" || args[0] == "--open-url")) {
                SetDllDirectory(null);
                ProcessStartInfo action = new ProcessStartInfo(shellHelper);
                action.UseShellExecute = false; action.CreateNoWindow = true;
                action.Arguments = (args[0] == "--open-folder" ? "folder " : "url ") +
                    "\"" + args[1].Replace("\"", "") + "\"";
                using (Process helper = Process.Start(action)) { helper.WaitForExit(); return helper.ExitCode; }
            }
#endif
            byte[] payload = Resource("app.lzms");
            string digest = Digest(payload);
            string target = Path.Combine(cache, digest);
            string executable = Path.Combine(target, "YT-Duo.exe");
            FileStream gate = null;
            FileStream lease = null;
            for (int attempt = 0; attempt < 300 && gate == null; attempt++) {
                try { gate = new FileStream(Path.Combine(cache, "extract.lock"),
                    FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None); }
                catch (IOException) { Thread.Sleep(100); }
            }
            if (gate == null) throw new IOException("Another startup is still extracting. Try again shortly.");
            using (gate) {
                if (!RuntimeReady(target)) {
                    string stage = Path.Combine(cache, "stage-" + Guid.NewGuid().ToString("N"));
                    Directory.CreateDirectory(stage);
                    try {
                        string prefix = Path.GetFullPath(stage) + Path.DirectorySeparatorChar;
                        using (MemoryStream data = new MemoryStream(ExpandPayload(payload)))
                        using (ZipArchive archive = new ZipArchive(data, ZipArchiveMode.Read)) {
                            foreach (ZipArchiveEntry entry in archive.Entries) {
                                string destination = Path.GetFullPath(Path.Combine(stage, entry.FullName));
                                if (!destination.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
                                    throw new InvalidDataException("Invalid bundled path.");
                                if (entry.Name.Length == 0) { Directory.CreateDirectory(destination); continue; }
                                Directory.CreateDirectory(Path.GetDirectoryName(destination));
                                using (Stream input = entry.Open())
                                using (FileStream output = File.Create(destination)) input.CopyTo(output);
                            }
                        }
                        if (!RuntimeReady(stage))
                            throw new InvalidDataException("The application payload is incomplete.");
                        string backup = PreserveDamagedRuntime(target);
                        try { Directory.Move(stage, target); }
                        catch (Exception error) {
                            if (backup != null) {
                                try { Directory.Move(backup, target); }
                                catch (IOException) {}
                                catch (UnauthorizedAccessException) {}
                                throw new IOException("Runtime activation failed. Previous files are preserved at " +
                                    (Directory.Exists(backup) ? backup : target) + ". " + error.Message, error);
                            }
                            throw;
                        }
                    } finally {
                        if (Directory.Exists(stage)) Directory.Delete(stage, true);
                    }
                }
                string leasePath = Path.Combine(target, "in-use.lock");
                if (!File.Exists(leasePath)) using (File.Create(leasePath)) {}
                lease = new FileStream(leasePath, FileMode.Open, FileAccess.Read, FileShare.Read);



            }
            if (!File.Exists(executable)) throw new IOException("The cached app is missing. Remove its runtime cache and retry.");
            ProcessStartInfo start = new ProcessStartInfo(executable);
            start.UseShellExecute = false;
            start.WorkingDirectory = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
#if NATIVE_DESKTOP
            if (String.IsNullOrEmpty(Environment.GetEnvironmentVariable("YTDUO_HOME")))
                start.EnvironmentVariables["YTDUO_HOME"] = start.WorkingDirectory;
#else
            if (String.IsNullOrEmpty(Environment.GetEnvironmentVariable("YTDUO_HOME")))
                start.EnvironmentVariables["YTDUO_HOME"] = File.Exists(Path.Combine(
                    start.WorkingDirectory, "installed.txt")) ? Path.Combine(
                    Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                    "YT-Duo", "data") : start.WorkingDirectory;
            start.EnvironmentVariables["YTDUO_INSTALLED"] = File.Exists(Path.Combine(start.WorkingDirectory, "installed.txt")) ? "1" : "0";
            start.EnvironmentVariables["YTDUO_LAUNCHER"] = Assembly.GetExecutingAssembly().Location;
            start.EnvironmentVariables["YTDUO_LAUNCHER_PID"] = Process.GetCurrentProcess().Id.ToString();
            start.EnvironmentVariables["YTDUO_SHELL_HELPER"] = shellHelper;
#endif
            using (lease)
            using (Process child = Process.Start(start)) {
                child.WaitForExit();
                return child.ExitCode;
            }
        } catch (Exception error) {
            string errorReport = Environment.GetEnvironmentVariable("YTDUO_STARTUP_ERROR_REPORT");
            if (!String.IsNullOrWhiteSpace(errorReport)) {
                File.WriteAllText(errorReport, error.Message);
                return 1;
            }
            MessageBox.Show("YT-Duo could not start.\n\n" + error.Message,
                "YT-Duo", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }
}
