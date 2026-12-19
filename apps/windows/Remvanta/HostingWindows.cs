// What a person at this PC sees when someone wants to connect, and while they are connected:
// the question, and a banner that stays on top with a Stop button.
using System;
using System.Linq;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Remvanta.Core;
using Windows.Graphics;

namespace Remvanta;

internal sealed class HostingWindows
{
    private readonly CoreModel core = CoreModel.Shared;
    private Window? question;
    private string questionFor = "";
    private Window? banner;
    private string bannerShows = "";
    private bool closing;

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr window);

    public HostingWindows()
    {
        core.Changed += Update;
        core.SessionChanged += _ => Update();
        Update();
    }

    public void Close()
    {
        closing = true;
        question?.Close();
        banner?.Close();
    }

    private static Window Topmost(string title, int width, int height, bool frame)
    {
        var window = new Window { Title = title };
        window.AppWindow.SetIcon(Ui.AssetPath("remvanta.ico"));
        if (window.AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.IsAlwaysOnTop = true;
            presenter.IsResizable = false;
            presenter.IsMaximizable = false;
            presenter.IsMinimizable = false;
            if (!frame) presenter.SetBorderAndTitleBar(true, false);
        }
        // AppWindow sizes are in pixels: scale them to the screen the window opens on.
        var area = DisplayArea.GetFromWindowId(window.AppWindow.Id, DisplayAreaFallback.Primary);
        double scale = GetDpiForWindow(WinRT.Interop.WindowNative.GetWindowHandle(window)) / 96.0;
        window.AppWindow.Resize(new SizeInt32((int)(width * scale), (int)(height * scale)));
        int x = area.WorkArea.X + (area.WorkArea.Width - (int)(width * scale)) / 2;
        window.AppWindow.Move(new PointInt32(x, frame ? area.WorkArea.Y + (area.WorkArea.Height - (int)(height * scale)) / 3 : area.WorkArea.Y + 8));
        return window;
    }

    private void Update()
    {
        if (closing) return;

        // A development build can answer by itself, view only, for tests.
        if (CoreModel.DevOption("AUTOAPPROVE") == "1" && core.Requests.Count > 0)
        {
            core.Decide(core.Requests[0].SessionId, true, false);
            return;
        }

        var request = core.Requests.FirstOrDefault();
        if (request is null)
        {
            questionFor = "";
            var old = question;
            question = null;
            old?.Close();
        }
        else if (request.SessionId != questionFor)
        {
            questionFor = request.SessionId;
            var old = question;
            question = null;
            old?.Close();
            question = Question(request);
            question.Activate();
        }

        var session = core.HostSessions.FirstOrDefault();
        if (session is null)
        {
            bannerShows = "";
            var old = banner;
            banner = null;
            old?.Close();
            return;
        }
        string who = session.PeerName.Length > 0 ? session.PeerName : "Someone";
        string title = session.State switch
        {
            "connected" => session.CanControl ? $"{who} is controlling this PC" : $"{who} is viewing this PC",
            "reconnecting" => $"{who} is reconnecting",
            _ => $"{who} is connecting",
        };
        var lastFile = session.Transfers.LastOrDefault();
        string detail = session.FileNote.Length > 0 ? session.FileNote
            : lastFile is not null ? $"{lastFile.Name}: {lastFile.StatusText(who)}"
            : session.ClipboardNote.Length > 0 ? session.ClipboardNote : string.Join(", ", new[] { session.Unattended ? "Unattended: nobody here was asked" : "", session.TrustText, session.RouteText, session.CanUseClipboard ? "Clipboard allowed" : "", session.CanPassFiles ? "Files allowed" : "", session.CanHear ? "They hear this PC's sound" : "" }.Where(t => t.Length > 0));
        bool canSend = session.State == "connected" && session.CanPassFiles;
        if (banner is not null && bannerShows == title + detail + canSend) return;
        bannerShows = title + detail + canSend;
        banner ??= Topmost("Remvanta sharing banner", 620, 64, frame: false);
        // The banner cannot be closed while the PC is shared: only Stop ends it.
        banner.Closed -= KeepBanner;
        banner.Closed += KeepBanner;
        banner.Content = BannerContent(title, detail, canSend ? session.Id : "");
        banner.AppWindow.Show(activateWindow: false);
    }

    private void KeepBanner(object sender, WindowEventArgs args)
    {
        if (!closing && banner is not null && core.HostSessions.Any()) args.Handled = true;
    }

    private UIElement BannerContent(string title, string detail, string sendFilesIn)
    {
        var texts = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        texts.Children.Add(Ui.Text(title, bold: true));
        texts.Children.Add(Ui.Text(detail, 11, secondary: true));
        var stop = new Button { Content = "Stop", VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(stop, "Stop sharing this PC");
        stop.Click += (_, _) => core.EndAllHostSessions();
        var dot = new Microsoft.UI.Xaml.Shapes.Ellipse { Width = 10, Height = 10, Fill = new SolidColorBrush(Ui.Bad), VerticalAlignment = VerticalAlignment.Center };
        var grid = new Grid { ColumnSpacing = 12, Padding = new Thickness(16, 8, 12, 8), BorderBrush = new SolidColorBrush(Ui.Bad), BorderThickness = new Thickness(1) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.Children.Add(dot);
        Grid.SetColumn(texts, 1);
        grid.Children.Add(texts);
        if (sendFilesIn.Length > 0)
        {
            // The person here chooses each file that leaves this PC. The other side chooses whether to take it.
            var sendFile = new Button { Content = "Send file…", VerticalAlignment = VerticalAlignment.Center };
            sendFile.Click += async (_, _) =>
            {
                if (banner is null) return;
                string? path = await Ui.PickFile(banner);
                if (path is not null) core.SendFile(sendFilesIn, path);
            };
            Grid.SetColumn(sendFile, 2);
            grid.Children.Add(sendFile);
        }
        Grid.SetColumn(stop, 3);
        grid.Children.Add(stop);
        return grid;
    }

    private Window Question(SessionRequest request)
    {
        var window = Topmost("Connection request", 500, 290 + (request.AsksControl ? 40 : 0) + (request.AsksClipboard ? 40 : 0) + (request.AsksFiles ? 40 : 0) + (request.AsksAudio ? 40 : 0), frame: true);
        string who = request.UserName.Length > 0 ? request.UserName : "Someone";
        var control = new CheckBox { Content = "Also let them use the mouse and keyboard", IsChecked = false };
        AutomationProperties.SetHelpText(control, "Leave this off to let them watch only.");
        var clipboard = new CheckBox { Content = "Also let them use the clipboard", IsChecked = false };
        AutomationProperties.SetHelpText(clipboard, "They can put text on this PC's clipboard and take the text that is on it, each time they choose to.");
        var files = new CheckBox { Content = "Also let them send files to this PC", IsChecked = false };
        AutomationProperties.SetHelpText(files, "Files go to the Remvanta folder in Downloads and never replace a file. They cannot take files from this PC; you can send them one from the banner.");
        var audio = new CheckBox { Content = "Also let them hear this PC's sound", IsChecked = false };
        AutomationProperties.SetHelpText(audio, "They hear what this PC plays, for as long as the session lasts. The microphone is not used.");
        var left = Ui.Text("", secondary: true);
        left.VerticalAlignment = VerticalAlignment.Center;
        var decline = new Button { Content = "Decline", };
        if (Ui.AccentButton is { } accent) decline.Style = accent;
        var allow = new Button { Content = "Allow" };
        bool answered = false;
        void Answer(bool approve)
        {
            if (answered) return;
            answered = true;
            core.Decide(request.SessionId, approve, approve && control.IsChecked == true, approve && request.AsksClipboard && clipboard.IsChecked == true,
                approve && request.AsksFiles && files.IsChecked == true, approve && request.AsksAudio && audio.IsChecked == true);
        }
        decline.Click += (_, _) => Answer(false);
        allow.Click += (_, _) => Answer(true);
        // Closing the question, or Escape, is the same as declining it.
        window.Closed += (_, _) =>
        {
            if (ReferenceEquals(question, window)) Answer(false);
        };

        var head = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 14 };
        head.Children.Add(Ui.Logo(44));
        var titles = new StackPanel { Spacing = 3 };
        titles.Children.Add(Ui.Heading($"{who} wants to see this PC", 17));
        titles.Children.Add(Ui.Text(request.FromBrowser ? $"From a web browser, “{request.ControllerName}”. A browser can only watch."
            : $"From the device “{request.ControllerName}”", secondary: true));
        head.Children.Add(titles);

        var buttons = new Grid { ColumnSpacing = 8 };
        buttons.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        buttons.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        buttons.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        buttons.Children.Add(left);
        Grid.SetColumn(decline, 1);
        buttons.Children.Add(decline);
        Grid.SetColumn(allow, 2);
        buttons.Children.Add(allow);

        var body = new StackPanel { Spacing = 14, Padding = new Thickness(22) };
        body.Children.Add(head);
        body.Children.Add(Ui.Text("They will see everything on this PC's screen."));
        if (request.AsksControl) body.Children.Add(control);
        if (request.AsksClipboard) body.Children.Add(clipboard);
        if (request.AsksFiles) body.Children.Add(files);
        if (request.AsksAudio) body.Children.Add(audio);
        body.Children.Add(Ui.Text("A banner stays on screen while they are connected, and you can stop at any time.", secondary: true));
        body.Children.Add(buttons);
        var escape = new Microsoft.UI.Xaml.Input.KeyboardAccelerator { Key = Windows.System.VirtualKey.Escape };
        escape.Invoked += (_, e) =>
        {
            Answer(false);
            e.Handled = true;
        };
        body.KeyboardAccelerators.Add(escape);
        window.Content = body;
        // Declining is the default: it has the focus.
        body.Loaded += (_, _) => decline.Focus(FocusState.Programmatic);

        var timer = window.DispatcherQueue.CreateTimer();
        timer.Interval = TimeSpan.FromSeconds(1);
        void Tick()
        {
            int seconds = Math.Max(0, (int)(request.ExpiresAt - DateTimeOffset.UtcNow).TotalSeconds);
            left.Text = seconds > 0 ? $"This request ends in {seconds} s" : "This request has ended";
            allow.IsEnabled = seconds > 0;
        }
        timer.Tick += (_, _) => Tick();
        timer.Start();
        window.Closed += (_, _) => timer.Stop();
        Tick();
        return window;
    }
}
