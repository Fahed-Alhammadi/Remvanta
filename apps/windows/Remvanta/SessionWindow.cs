// One session this PC controls: the remote screen, what protects it, and the way out.
using System;
using System.Linq;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Text.Json.Nodes;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Remvanta.Core;
using Windows.Foundation;
using Windows.Graphics;

namespace Remvanta;

/// Draws the newest picture and turns this PC's mouse and keyboard into the control
/// channel's messages (contracts/control.md).
internal sealed class RemoteView : UserControl
{
    private readonly Image image = new() { Stretch = Stretch.Uniform };
    private WriteableBitmap? bitmap;
    private readonly string sessionId;
    /// Input is sent only while this is true: the session allows control and is connected.
    public bool Control { get; set; }
    public bool HasPicture => bitmap is not null;
    public event Action? FirstPicture;

    public RemoteView(string sessionId)
    {
        this.sessionId = sessionId;
        IsTabStop = true;
        Content = new Grid { Background = new SolidColorBrush(Microsoft.UI.Colors.Black), Children = { image } };
        CoreModel.Shared.Frame += OnFrame;
        Unloaded += (_, _) => CoreModel.Shared.Frame -= OnFrame;
        LostFocus += (_, _) => Send(new JsonObject { ["t"] = "release" });
    }

    private void OnFrame(string id, int width, int height, int stride, byte[] bgra)
    {
        if (id != sessionId) return;
        bool first = bitmap is null;
        if (bitmap is null || bitmap.PixelWidth != width || bitmap.PixelHeight != height)
        {
            bitmap = new WriteableBitmap(width, height);
            image.Source = bitmap;
        }
        using (var pixels = bitmap.PixelBuffer.AsStream())
        {
            if (stride == width * 4)
            {
                pixels.Write(bgra, 0, width * height * 4);
            }
            else
            {
                for (int row = 0; row < height; row++) pixels.Write(bgra, row * stride, width * 4);
            }
        }
        bitmap.Invalidate();
        if (first) FirstPicture?.Invoke();
    }

    private void Send(JsonObject input)
    {
        if (Control) CoreModel.Shared.Input(sessionId, input);
    }

    /// A point in this control as fractions of the remote screen. False outside the picture.
    private bool Position(Point at, out double x, out double y)
    {
        x = y = 0;
        if (bitmap is null || ActualWidth <= 0 || ActualHeight <= 0) return false;
        double scale = Math.Min(ActualWidth / bitmap.PixelWidth, ActualHeight / bitmap.PixelHeight);
        double width = bitmap.PixelWidth * scale, height = bitmap.PixelHeight * scale;
        x = (at.X - (ActualWidth - width) / 2) / width;
        y = (at.Y - (ActualHeight - height) / 2) / height;
        bool inside = x >= 0 && x <= 1 && y >= 0 && y <= 1;
        x = Math.Clamp(x, 0, 1);
        y = Math.Clamp(y, 0, 1);
        return inside;
    }

    protected override void OnPointerMoved(PointerRoutedEventArgs e)
    {
        var point = e.GetCurrentPoint(this);
        // While a button is held the pointer is captured, so moves outside the picture still count.
        if (Position(point.Position, out double x, out double y) || point.IsInContact) Send(new JsonObject { ["t"] = "move", ["x"] = x, ["y"] = y });
    }

    private void Button(PointerRoutedEventArgs e, bool down)
    {
        var point = e.GetCurrentPoint(this);
        string? name = point.Properties.PointerUpdateKind switch
        {
            PointerUpdateKind.LeftButtonPressed or PointerUpdateKind.LeftButtonReleased => "left",
            PointerUpdateKind.RightButtonPressed or PointerUpdateKind.RightButtonReleased => "right",
            PointerUpdateKind.MiddleButtonPressed or PointerUpdateKind.MiddleButtonReleased => "middle",
            _ => null,
        };
        if (name is null) return;
        bool inside = Position(point.Position, out double x, out double y);
        // A release outside the picture still has to arrive, at the nearest edge.
        if (down && !inside) return;
        if (down)
        {
            Focus(FocusState.Pointer);
            CapturePointer(e.Pointer);
        }
        else
        {
            ReleasePointerCapture(e.Pointer);
        }
        Send(new JsonObject { ["t"] = "button", ["button"] = name, ["down"] = down, ["x"] = x, ["y"] = y });
        e.Handled = true;
    }

    protected override void OnPointerPressed(PointerRoutedEventArgs e) => Button(e, true);
    protected override void OnPointerReleased(PointerRoutedEventArgs e) => Button(e, false);

    protected override void OnPointerWheelChanged(PointerRoutedEventArgs e)
    {
        var properties = e.GetCurrentPoint(this).Properties;
        // One notch is 120. Up is positive on both sides; sideways Windows counts right as
        // positive and the control channel counts left as positive.
        double notches = Math.Clamp(properties.MouseWheelDelta / 120.0, -100, 100);
        Send(properties.IsHorizontalMouseWheel
            ? new JsonObject { ["t"] = "scroll", ["dx"] = -notches, ["dy"] = 0 }
            : new JsonObject { ["t"] = "scroll", ["dx"] = 0, ["dy"] = notches });
        e.Handled = true;
    }

    private void Key(KeyRoutedEventArgs e, bool down)
    {
        e.Handled = true;
        // Holding a key repeats on the remote computer by itself.
        if (down && e.KeyStatus.WasKeyDown) return;
        // The physical key, whatever the keyboard layout is.
        if (Native.KeyName(e.KeyStatus.ScanCode, e.KeyStatus.IsExtendedKey) is string code)
        {
            Send(new JsonObject { ["t"] = "key", ["code"] = code, ["down"] = down });
        }
    }

    protected override void OnKeyDown(KeyRoutedEventArgs e) => Key(e, true);
    protected override void OnKeyUp(KeyRoutedEventArgs e) => Key(e, false);
}

public sealed class SessionWindow : Window
{
    private readonly CoreModel core = CoreModel.Shared;
    private readonly string sessionId;
    private readonly RemoteView view;
    private readonly TextBlock trust = Ui.Text("", bold: true);
    private readonly TextBlock route = Ui.Text("", secondary: true);
    private readonly TextBlock mode = Ui.Text("", secondary: true);
    private readonly TextBlock note = Ui.Text("", secondary: true);
    private readonly Button sound = new() { Content = "Sound on" };
    private readonly ComboBox screen = new() { MinWidth = 150 };
    private string screensShown = "";
    private bool fillingScreens;
    private readonly DropDownButton clipboard = new() { Content = "Clipboard" };
    private readonly Button sendFile = new() { Content = "Send file…" };
    private readonly StackPanel files = new() { Spacing = 6, Padding = new Thickness(14, 8, 10, 8) };
    private string filesShown = "";
    private readonly Button compare = new() { Content = "Compare codes…" };
    private readonly Button end = new() { Content = "End session" };
    private readonly TextBlock message = Ui.Text("");
    private readonly ProgressRing busy = new() { IsActive = true, Width = 28, Height = 28 };
    private readonly Border overlay = new();

    /// Fills the list of screens when it changed, and marks the one that is shown.
    private void RenderScreens(SessionInfo session)
    {
        screen.Visibility = session.State == "connected" && session.Displays.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
        string now = string.Join('|', session.Displays.Select(d => $"{d.Id}:{d.Label}")) + "|" + session.CurrentDisplay;
        if (now == screensShown) return;
        screensShown = now;
        fillingScreens = true;
        screen.Items.Clear();
        foreach (var display in session.Displays)
        {
            var item = new ComboBoxItem { Content = display.Label, Tag = display.Id };
            screen.Items.Add(item);
            if (display.Id == session.CurrentDisplay) screen.SelectedItem = item;
        }
        fillingScreens = false;
    }

    public SessionWindow(string sessionId)
    {
        this.sessionId = sessionId;
        view = new RemoteView(sessionId);
        AppWindow.Resize(new SizeInt32(1180, 800));
        AppWindow.SetIcon(Ui.AssetPath("remvanta.ico"));

        var bar = new Grid { Padding = new Thickness(14, 8, 10, 8), ColumnSpacing = 14, Background = Ui.ThemeBrush("LayerFillColorDefaultBrush") };
        for (int i = 0; i < 3; i++) bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        bar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        for (int i = 0; i < 6; i++) bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        AutomationProperties.SetHelpText(sound, "Plays the other computer's sound on this PC, or stops playing it.");
        sound.Click += (_, _) =>
        {
            if (core.Sessions.TryGetValue(sessionId, out var now)) core.SetMuted(sessionId, !now.Muted);
        };
        // The other computer's screens. Shown only when it has two or more.
        AutomationProperties.SetName(screen, "Screen");
        AutomationProperties.SetHelpText(screen, "The other computer has more than one screen. Choose the one to show.");
        screen.SelectionChanged += (_, _) =>
        {
            if (!fillingScreens && screen.SelectedItem is ComboBoxItem { Tag: string id }) core.SelectDisplay(sessionId, id);
        };
        sendFile.Click += async (_, _) =>
        {
            string? path = await Ui.PickFile(this);
            if (path is not null) core.SendFile(sessionId, path);
        };
        // Text moves only when one of these two is chosen. At most 64 KB, text only.
        var send = new MenuFlyoutItem { Text = "Send this PC's clipboard text" };
        var fetch = new MenuFlyoutItem { Text = "Get the other computer's clipboard text" };
        send.Click += (_, _) => core.ClipboardSend(sessionId);
        fetch.Click += (_, _) => core.ClipboardFetch(sessionId);
        var menu = new MenuFlyout();
        menu.Items.Add(send);
        menu.Items.Add(fetch);
        clipboard.Flyout = menu;
        note.TextTrimming = TextTrimming.CharacterEllipsis;
        UIElement[] items = { trust, route, mode, note, sound, screen, clipboard, sendFile, compare, end };
        for (int i = 0; i < items.Length; i++)
        {
            ((FrameworkElement)items[i]).VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn((FrameworkElement)items[i], i);
            bar.Children.Add(items[i]);
        }
        compare.Click += (_, _) => CompareCodes();
        end.Click += (_, _) => core.End(sessionId);

        message.Foreground = new SolidColorBrush(Microsoft.UI.Colors.White);
        message.TextAlignment = TextAlignment.Center;
        AutomationProperties.SetLiveSetting(message, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        var box = new StackPanel { Spacing = 12, MaxWidth = 420, Padding = new Thickness(24) };
        box.Children.Add(busy);
        box.Children.Add(message);
        overlay.Child = box;
        overlay.CornerRadius = new CornerRadius(8);
        overlay.Background = new SolidColorBrush(Windows.UI.Color.FromArgb(184, 0, 0, 0));
        overlay.HorizontalAlignment = HorizontalAlignment.Center;
        overlay.VerticalAlignment = VerticalAlignment.Center;

        var layout = new Grid();
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        layout.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        files.Background = Ui.ThemeBrush("LayerFillColorDefaultBrush");
        files.Visibility = Visibility.Collapsed;
        Grid.SetRow(files, 2);
        layout.Children.Add(files);
        layout.Children.Add(bar);
        Grid.SetRow(view, 1);
        layout.Children.Add(view);
        Grid.SetRow(overlay, 1);
        layout.Children.Add(overlay);
        Content = layout;

        core.SessionChanged += OnSessionChanged;
        view.FirstPicture += Render;
        Closed += (_, _) =>
        {
            core.SessionChanged -= OnSessionChanged;
            // Closing the window ends the session.
            if (core.Sessions.TryGetValue(sessionId, out var session) && session.State != "ended") core.End(sessionId);
            core.Sessions.Remove(sessionId);
        };
        Render();
    }

    private void OnSessionChanged(string id)
    {
        if (id == sessionId) Render();
    }

    private void Render()
    {
        if (!core.Sessions.TryGetValue(sessionId, out var session)) return;
        string peer = session.PeerName.Length > 0 ? session.PeerName : "that computer";
        Title = session.PeerName.Length > 0 ? session.PeerName : "Session";
        trust.Text = session.TrustText;
        route.Text = session.RouteText;
        mode.Text = !session.IsLive ? "" : session.CanControl ? "View and control" : "View only";
        note.Text = session.ClipboardNote;
        sendFile.Visibility = session.State == "connected" && session.CanPassFiles ? Visibility.Visible : Visibility.Collapsed;
        RenderFiles(session, peer);
        clipboard.Visibility = session.State == "connected" && session.CanUseClipboard ? Visibility.Visible : Visibility.Collapsed;
        RenderScreens(session);
        sound.Visibility = session.State == "connected" && session.CanHear ? Visibility.Visible : Visibility.Collapsed;
        sound.Content = session.Muted ? "Sound off" : "Sound on";
        compare.Visibility = session.IsLive && session.Trust != "verified" ? Visibility.Visible : Visibility.Collapsed;
        end.Visibility = session.State != "ended" ? Visibility.Visible : Visibility.Collapsed;
        view.Control = session.CanControl && session.State == "connected";
        AutomationProperties.SetName(view, $"Screen of {peer}");

        bool showing = session.State == "connected" && view.HasPicture;
        overlay.Visibility = showing ? Visibility.Collapsed : Visibility.Visible;
        busy.Visibility = session.State == "ended" ? Visibility.Collapsed : Visibility.Visible;
        message.Text = session.State switch
        {
            "requested" => $"Waiting for someone at {peer} to allow it…",
            "connecting" => "Connecting securely…",
            "reconnecting" => "The connection dropped. Trying again…",
            "ended" => session.EndText,
            _ => "Waiting for the first picture…",
        };
    }

    /// The files of this session, under the remote screen. Rebuilt only when something changed.
    private void RenderFiles(SessionInfo session, string peer)
    {
        string shows = session.FileNote + string.Concat(session.Transfers.Select(t => $"|{t.Id}:{t.State}:{t.Done}:{t.Error}"));
        if (shows == filesShown) return;
        filesShown = shows;
        files.Children.Clear();
        files.Visibility = session.Transfers.Count > 0 || session.FileNote.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        if (session.FileNote.Length > 0) files.Children.Add(Ui.Text(session.FileNote));
        foreach (var file in session.Transfers)
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10 };
            var name = Ui.Text(file.Name, bold: true);
            name.MaxWidth = 320;
            name.TextTrimming = TextTrimming.CharacterEllipsis;
            name.VerticalAlignment = VerticalAlignment.Center;
            var status = Ui.Text(file.StatusText(session.PeerName), secondary: true);
            status.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(name);
            row.Children.Add(status);
            if (file.State == "active" && file.Size > 0)
            {
                var progress = new ProgressBar { Minimum = 0, Maximum = file.Size, Value = file.Done, Width = 120, VerticalAlignment = VerticalAlignment.Center };
                AutomationProperties.SetName(progress, $"Progress of {file.Name}");
                row.Children.Add(progress);
            }
            string id = file.Id;
            if (file.State == "offered" && file.Receiving)
            {
                var decline = new Button { Content = "Decline" };
                decline.Click += (_, _) => core.CancelFile(sessionId, id);
                var save = new Button { Content = "Save" };
                save.Click += (_, _) => core.AcceptFile(sessionId, id);
                row.Children.Add(decline);
                row.Children.Add(save);
            }
            else if (file.IsOpen)
            {
                var cancel = new Button { Content = "Cancel" };
                cancel.Click += (_, _) => core.CancelFile(sessionId, id);
                row.Children.Add(cancel);
            }
            else if (file.State == "done" && file.Receiving && file.Path.Length > 0)
            {
                string folder = System.IO.Path.GetDirectoryName(file.Path) ?? "";
                var open = new Button { Content = "Open folder" };
                open.Click += (_, _) =>
                {
                    if (folder.Length > 0) System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo("explorer.exe", $"\"{folder}\"") { UseShellExecute = false });
                };
                row.Children.Add(open);
            }
            files.Children.Add(row);
        }
        if (session.Transfers.Any(t => !t.IsOpen) || session.FileNote.Length > 0)
        {
            var clear = new HyperlinkButton { Content = "Clear finished" };
            clear.Click += (_, _) => core.ClearFinishedFiles(sessionId);
            files.Children.Add(clear);
        }
    }

    private async void CompareCodes()
    {
        if (!core.Sessions.TryGetValue(sessionId, out var session)) return;
        string peer = session.PeerName.Length > 0 ? session.PeerName : "that computer";
        var code = Ui.Text(session.VerificationCode, 22, bold: true);
        code.FontFamily = new FontFamily("Cascadia Mono, Consolas");
        code.HorizontalAlignment = HorizontalAlignment.Center;
        var body = new StackPanel { Spacing = 12 };
        body.Children.Add(Ui.Text($"Ask the person at {peer} to open This PC (or This computer) in Remvanta and read you the verification code, by phone or face to face. It should be this:"));
        body.Children.Add(code);
        body.Children.Add(Ui.Text("The connection is already encrypted. Comparing the code proves that the encryption ends at that computer and nowhere else. You only need to do it once for each device.", secondary: true));
        if (session.KeyProtection == "software")
        {
            body.Children.Add(Ui.Text("That computer keeps its device key in a file that only its user account can read, not in secure hardware.", secondary: true));
        }
        var dialog = new ContentDialog
        {
            XamlRoot = Content.XamlRoot,
            Title = $"Compare codes with {peer}",
            Content = body,
            PrimaryButtonText = "They match",
            SecondaryButtonText = "They do not match",
            CloseButtonText = "Not now",
            DefaultButton = ContentDialogButton.Close,
        };
        var answer = await dialog.ShowAsync();
        if (answer == ContentDialogResult.Primary) core.VerifyPeer(session.PeerDeviceId);
        // A code that does not match means someone may be in between: stop at once.
        if (answer == ContentDialogResult.Secondary) core.End(sessionId);
    }
}
