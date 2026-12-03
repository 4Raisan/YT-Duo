using System;
using System.Diagnostics;
using System.IO;
using System.Windows;
using System.Windows.Controls;

sealed class Prototype : Window {
    readonly TextBox link = new TextBox { Margin = new Thickness(0, 8, 0, 8) };
    readonly TextBox output = new TextBox { IsReadOnly = true, TextWrapping = TextWrapping.Wrap,
        VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
    readonly Button download = new Button { Content = "Download", Height = 34 };
    Process worker;

    Prototype() {
        Title = "YT-Duo WPF prototype";
        Width = 550;
        Height = 350;
        var panel = new DockPanel { Margin = new Thickness(18) };
        var controls = new StackPanel();
        controls.Children.Add(new TextBlock { Text = "YouTube link" });
        controls.Children.Add(link);
        controls.Children.Add(download);
        DockPanel.SetDock(controls, Dock.Top);
        panel.Children.Add(controls);
        panel.Children.Add(output);
        Content = panel;
        download.Click += delegate { StartDownload(); };
        Closing += delegate(object sender, System.ComponentModel.CancelEventArgs e) {
            if (worker != null && !worker.HasExited) {
                e.Cancel = true;
                Append("Wait for the download to finish before closing this prototype.");
            }
        };
    }

    void Append(string line) {
        output.AppendText(line + Environment.NewLine);
        output.ScrollToEnd();
    }

    void StartDownload() {
        Uri url;
        if (!Uri.TryCreate(link.Text.Trim(), UriKind.Absolute, out url) ||
            url.Scheme != "https" || url.UserInfo.Length != 0 ||
            !(url.Host == "youtu.be" || url.Host == "youtube.com" || url.Host.EndsWith(".youtube.com"))) {
            Append("Enter an HTTPS YouTube link.");
            return;
        }
        string root = Path.GetFullPath(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, ".."));
        string source = Path.Combine(root, "src");
        if (!Directory.Exists(Path.Combine(source, "ytduo"))) {
            Append("Build and run the prototype from the YT-Duo checkout.");
            return;
        }
        var start = new ProcessStartInfo("py.exe", "-3 -u -m ytduo -- \"" + url.AbsoluteUri.Replace("\"", "%22") + "\"") {
            WorkingDirectory = root, UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardOutput = true, RedirectStandardError = true
        };
        start.EnvironmentVariables["PYTHONPATH"] = source;
        start.EnvironmentVariables["PYTHONIOENCODING"] = "utf-8";
        start.StandardOutputEncoding = System.Text.Encoding.UTF8;
        start.StandardErrorEncoding = System.Text.Encoding.UTF8;
        var process = new Process { StartInfo = start };
        DataReceivedEventHandler print = delegate(object sender, DataReceivedEventArgs args) {
            if (args.Data != null) Dispatcher.BeginInvoke(new Action(() => Append(args.Data)));
        };
        process.OutputDataReceived += print;
        process.ErrorDataReceived += print;
        try {
            process.Start();
            worker = process;
            download.IsEnabled = false;
            output.Clear();
            process.BeginOutputReadLine();
            process.BeginErrorReadLine();
            System.Threading.ThreadPool.QueueUserWorkItem(delegate {
                process.WaitForExit();
                Dispatcher.BeginInvoke(new Action(() => {
                    Append(process.ExitCode == 0 ? "Finished." : "Download failed.");
                    worker = null;
                    download.IsEnabled = true;
                    process.Dispose();
                }));
            });
        } catch (System.ComponentModel.Win32Exception error) {
            Append(error.Message);
            process.Dispose();
        }
    }

    [STAThread]
    static void Main(string[] args) {
        var window = new Prototype();
        if (args.Length == 1) window.ContentRendered += delegate {
            var process = Process.GetCurrentProcess();
            File.WriteAllText(args[0], process.WorkingSet64.ToString());
            window.Close();
        };
        new Application().Run(window);
    }
}
