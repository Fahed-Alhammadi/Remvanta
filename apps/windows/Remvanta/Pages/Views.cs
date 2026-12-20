// The pages of the main window. Each one is built from the core's current state; the main
// window builds it again when that state changes.
using System;
using System.Collections.Generic;
using System.Linq;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Remvanta.Core;

namespace Remvanta.Pages;

internal static class Views
{
    /// What the person has typed, kept while a page is built again.
    private static readonly Dictionary<string, string> Typed = new();

    private static TextBox Field(string key, string label, string placeholder, string initial = "")
    {
        var box = new TextBox { PlaceholderText = placeholder, Text = Typed.GetValueOrDefault(key, initial), MinWidth = 260 };
        AutomationProperties.SetName(box, label);
        box.TextChanged += (_, _) => Typed[key] = box.Text;
        return box;
    }

    private static Button Primary(string text, bool enabled, Action action)
    {
        var button = new Button { Content = text, IsEnabled = enabled, };
        if (Ui.AccentButton is { } accent) button.Style = accent;
        button.Click += (_, _) => action();
        return button;
    }

    private static Button Plain(string text, Action action)
    {
        var button = new Button { Content = text };
        button.Click += (_, _) => action();
        return button;
    }

    private static UIElement Centered(params UIElement[] parts)
    {
        var stack = new StackPanel { Spacing = 12, MaxWidth = 440, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        foreach (var part in parts)
        {
            if (part is FrameworkElement element && element is not TextBox) element.HorizontalAlignment = HorizontalAlignment.Center;
            if (part is TextBlock block) block.TextAlignment = TextAlignment.Center;
            stack.Children.Add(part);
        }
        return stack;
    }

    public static UIElement Broken() => Centered(Ui.Text("Remvanta could not start its core. Install Remvanta again."));

    // ------------------------------------------------------------ first start

    public static UIElement Setup(CoreModel core)
    {
        var address = Field("server", "Line from the console, or the server's address", "https://remvanta.example.com#ABCD-EFGH-2345-QRST-UVWX");
        void Go()
        {
            if (address.Text.Trim().Length > 0) core.SetServer(address.Text);
        }
        address.KeyDown += (_, e) =>
        {
            if (e.Key == Windows.System.VirtualKey.Enter) Go();
        };
        return Centered(
            Ui.Logo(64),
            Ui.Heading("Add this PC to Remvanta", 22),
            Ui.Text("In your Remvanta console choose Add a computer, copy the line it shows and paste it here. People in this PC's group can then connect when nobody is here. To only use other computers from this PC, type just the server's address.", secondary: true),
            address,
            Primary("Continue", true, Go));
    }

    // ------------------------------------------------------------ devices

    public static UIElement Devices(CoreModel core, MainWindow window)
    {
        if (!core.SignedIn)
        {
            return Centered(
                Ui.Heading("Sign in to see your devices", 18),
                Ui.Text("Sign-in happens in your browser, on your server's own page. This app never sees your password.", secondary: true),
                Primary(core.SigningIn ? "Waiting for your browser…" : "Sign in", !core.SigningIn, core.SignIn));
        }
        if (!core.Enrolled)
        {
            return Centered(
                Ui.Heading("Add this PC to your server first", 18),
                Ui.Text("Every computer that connects, or is connected to, is a device your server knows.", secondary: true),
                Primary("Open This PC", true, () => window.Show("thisPc")));
        }

        var header = new Grid();
        header.Children.Add(Ui.Heading("Devices"));
        var refresh = Plain("Refresh", core.RefreshDevices);
        refresh.HorizontalAlignment = HorizontalAlignment.Right;
        header.Children.Add(refresh);

        var parts = new List<UIElement> { header };
        var others = core.OtherDevices.ToList();
        if (core.DevicesLoaded && others.Count == 0)
        {
            parts.Add(Ui.Text("No other devices yet. Install Remvanta on another computer and add it to this server.", secondary: true));
        }
        foreach (var device in others)
        {
            var connect = Plain("Connect", () => AskToConnect(core, window, device));
            connect.IsEnabled = device.IsOnline;
            AutomationProperties.SetName(connect, $"Connect to {device.Name}");
            var texts = new StackPanel { Spacing = 2 };
            texts.Children.Add(Ui.Text(device.Name, bold: true));
            texts.Children.Add(Ui.Status(device.StatusText, device.Status switch { "ONLINE" => Ui.Good, "OFFLINE" => null, _ => Ui.Warn }));
            var row = Ui.Row("", null, connect);
            row.Children.RemoveAt(0);
            row.Children.Insert(0, texts);
            parts.Add(Ui.Card(row));
        }
        return Ui.Page(parts.ToArray());
    }

    private static async void AskToConnect(CoreModel core, MainWindow window, Device device)
    {
        var control = new CheckBox { Content = "Also ask to use its mouse and keyboard", IsChecked = true };
        var body = new StackPanel { Spacing = 12 };
        body.Children.Add(Ui.Text("Someone at that computer has to allow it. They can let you watch only."));
        body.Children.Add(control);
        var clipboard = new CheckBox { Content = "Also ask to use the clipboard", IsChecked = false };
        AutomationProperties.SetHelpText(clipboard, "Text moves only when you choose Send or Get in the session. Nothing is copied by itself.");
        if (device.OffersClipboard) body.Children.Add(clipboard);
        var files = new CheckBox { Content = "Also ask to send files", IsChecked = false };
        AutomationProperties.SetHelpText(files, "You choose each file. Up to 1 GB each.");
        if (device.OffersFiles) body.Children.Add(files);
        var audio = new CheckBox { Content = "Also ask to hear its sound", IsChecked = false };
        AutomationProperties.SetHelpText(audio, "What that computer plays comes out of this PC's speakers. Its microphone is never used.");
        if (device.OffersAudio) body.Children.Add(audio);
        // Offered only when someone at that computer turned it on there.
        var unattended = new CheckBox { Content = "Connect without asking (unattended)", IsChecked = false };
        if (device.UnattendedEnabled)
        {
            body.Children.Add(unattended);
            body.Children.Add(Ui.Text("Without asking, nobody at that computer is asked. A banner on its screen shows that you are connected.", 12, secondary: true));
        }
        var dialog = new ContentDialog
        {
            XamlRoot = window.Content.XamlRoot,
            Title = $"Connect to {device.Name}",
            Content = body,
            PrimaryButtonText = "Ask to connect",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) core.Connect(device.Id, control.IsChecked == true, device.UnattendedEnabled && unattended.IsChecked == true,
                device.OffersClipboard && clipboard.IsChecked == true, device.OffersFiles && files.IsChecked == true,
                device.OffersAudio && audio.IsChecked == true);
    }

    // ------------------------------------------------------------ this PC

    public static UIElement ThisPc(CoreModel core, MainWindow window)
    {
        var parts = new List<UIElement> { Ui.Heading("This PC") };
        if (!core.Enrolled)
        {
            string server = core.Organization.Length > 0 ? core.Organization : "your server";
            parts.Add(Ui.Text($"Add this PC to {server} so that it can connect to your other devices, and so that you can reach it.", secondary: true));
            var name = Field("name", "Name of this PC", "Name", Environment.MachineName);
            parts.Add(Ui.Card(Ui.Row("Name", null, name)));
            if (!core.NeedsEnrollmentCode)
            {
                parts.Add(!core.SignedIn
                    ? Primary(core.SigningIn ? "Waiting for your browser…" : "Sign in to add this PC", !core.SigningIn, core.SignIn)
                    : Primary(core.Enrolling ? "Adding…" : "Add this PC", !core.Enrolling, () =>
                    {
                        if (name.Text.Trim().Length > 0) core.AddThisPc(name.Text);
                    }));
            }
            else
            {
                parts.Add(Ui.Text("Your account cannot add devices by itself. Ask an admin of your server for a one-time code (Devices, Add device in the web console)."));
                var code = Field("code", "One-time code", "One-time code");
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
                row.Children.Add(code);
                row.Children.Add(Primary(core.Enrolling ? "Adding…" : "Add with code", !core.Enrolling, () =>
                {
                    if (code.Text.Trim().Length > 0 && name.Text.Trim().Length > 0) core.Enroll(code.Text, name.Text);
                }));
                parts.Add(row);
            }
            return Ui.Page(parts.ToArray());
        }

        var codeText = Ui.Text(core.VerificationCode);
        codeText.FontFamily = new FontFamily("Cascadia Mono, Consolas");
        codeText.IsTextSelectionEnabled = true;
        var copy = new Button { Content = "Copy" };
        AutomationProperties.SetName(copy, "Copy the verification code");
        copy.Click += (_, _) =>
        {
            Ui.Copy(core.VerificationCode);
            copy.Content = "Copied";
        };
        var codeRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10 };
        codeRow.Children.Add(codeText);
        codeRow.Children.Add(copy);
        parts.Add(Ui.Card(
            Ui.Row("Name", null, Ui.Text(core.DeviceName, secondary: true)),
            Ui.Row("Server", null, Ui.Status(core.Online ? "Connected" : "Not connected", core.Online ? Ui.Good : null)),
            Ui.Row("Verification code", null, codeRow),
            Ui.Row("Device key", null, Ui.Text(core.KeyProtection == "hardware" ? "In this PC's security chip (TPM)" : "In a file on this PC", secondary: true))));
        parts.Add(Ui.Text("When someone connects to this PC for the first time, they see this code. If you both see the same code, nobody is in between. "
            + (core.KeyProtection == "hardware" ? "The device key cannot be copied off this PC." : "The device key is in a file that only your user account can read."), 12, secondary: true));

        parts.Add(Ui.Heading("Sharing this PC", 15));
        var hosting = new ToggleSwitch { IsOn = core.Hosting, OnContent = "", OffContent = "", MinWidth = 0 };
        AutomationProperties.SetName(hosting, "Allow requests to connect to this PC");
        hosting.Toggled += (_, _) =>
        {
            if (hosting.IsOn != core.Hosting) core.SetHosting(hosting.IsOn);
        };
        parts.Add(Ui.Card(
            Ui.Row("Allow requests to connect to this PC", null, hosting),
            Ui.Row("Screen", "Windows shows a yellow border around the screen while it is shared.", Ui.Status("Ready", Ui.Good)),
            Ui.Row("Mouse and keyboard", "Works in normal windows. Windows that run as administrator, and the sign-in screen, cannot be controlled.", Ui.Status("Ready", Ui.Good))));
        parts.Add(Ui.Text("Every request is shown on this PC and you decide each time. While someone is connected, a banner stays on screen with a Stop button.", 12, secondary: true));
        if (core.Hosting)
        {
            parts.Add(Ui.Heading("Unattended access", 15));
            var unattended = new ToggleSwitch { IsOn = core.Unattended, OnContent = "", OffContent = "", MinWidth = 0 };
            AutomationProperties.SetName(unattended, "Allow connections when nobody is here");
            unattended.Toggled += (_, _) =>
            {
                if (unattended.IsOn == core.Unattended) return;
                if (!unattended.IsOn) { core.SetUnattended(false); return; }
                // Turning it on is asked once more; the switch goes back until the answer.
                unattended.IsOn = false;
                ConfirmUnattended(core, window);
            };
            parts.Add(Ui.Card(Ui.Row("Allow connections when nobody is here", null, unattended)));
            parts.Add(Ui.Text(core.Unattended
                ? "On. The people in this PC's group on your server can connect without asking, from the app or a browser. Your server's policy must allow it too, and the person must have signed in with two steps in the last 7 days. The banner still shows. Turning this off ends such sessions at once."
                : "Off. Every connection is asked on this PC first. Only someone at this PC can turn this on; your server's admin cannot.", 12, secondary: true));
        }
        parts.Add(Plain("Remove this PC…", () => ConfirmRemove(core, window)));
        return Ui.Page(parts.ToArray());
    }

    private static async void ConfirmUnattended(CoreModel core, MainWindow window)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = window.Content.XamlRoot,
            Title = "Allow connections when nobody is here?",
            Content = Ui.Text("People your server allows can then see this PC, and control it if the policy lets them, without anyone here saying yes. Who they are is decided by this PC's group on your server."),
            PrimaryButtonText = "Allow unattended access",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
        };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) core.SetUnattended(true);
    }

    private static async void ConfirmRemove(CoreModel core, MainWindow window)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = window.Content.XamlRoot,
            Title = "Remove this PC?",
            Content = Ui.Text("This PC forgets its device key. To use it again you add it again. An admin should also remove it in the web console."),
            PrimaryButtonText = "Remove",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
        };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) core.RemoveThisPc();
    }

    // ------------------------------------------------------------ settings

    private static string ServerHost(CoreModel core) => Uri.TryCreate(core.Server, UriKind.Absolute, out var uri) ? uri.Host : core.Server;

    public static UIElement Settings(CoreModel core, MainWindow window)
    {
        // The account card on top opens the Account page.
        string name = core.SignedIn && core.UserName.Length > 0 ? core.UserName : "Not signed in";
        var avatar = new PersonPicture { DisplayName = core.SignedIn ? core.UserName : "", Width = 44, Height = 44 };
        var texts = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
        texts.Children.Add(Ui.Text(name, bold: true));
        if (core.UserEmail.Length > 0) texts.Children.Add(Ui.Text(core.UserEmail, secondary: true));
        texts.Children.Add(Ui.Text(ServerHost(core), secondary: true));
        var card = new Grid { ColumnSpacing = 14, Padding = new Thickness(16, 12, 16, 12) };
        card.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        card.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        card.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        card.Children.Add(avatar);
        Grid.SetColumn(texts, 1);
        card.Children.Add(texts);
        var chevron = new FontIcon { Glyph = "\uE76C", FontSize = 12, Foreground = Ui.ThemeBrush("TextFillColorSecondaryBrush") };
        Grid.SetColumn(chevron, 2);
        card.Children.Add(chevron);
        var account = new Button
        {
            Content = card,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Padding = new Thickness(0),
            Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            BorderThickness = new Thickness(0),
        };
        AutomationProperties.SetName(account, $"{name}, {ServerHost(core)}. Opens your account");
        account.Click += (_, _) => window.Show("account");

        var parts = new List<UIElement>
        {
            Ui.Heading("Settings"),
            Ui.Card(account),
            Ui.Card(Ui.Row("Server", core.Server, Ui.Status(core.Online ? "Connected" : core.Enrolled ? "Not reachable" : "This PC is not added yet", core.Online ? Ui.Good : null))),
        };
        if (StartWithWindows.Supported)
        {
            var start = new ToggleSwitch { IsOn = StartWithWindows.Wanted, OnContent = "", OffContent = "", MinWidth = 0 };
            AutomationProperties.SetName(start, "Start Remvanta when I sign in to this PC");
            start.Toggled += (_, _) => StartWithWindows.Set(start.IsOn, core.Enrolled);
            parts.Add(Ui.Card(Ui.Row("Start Remvanta when I sign in to this PC",
                "So this PC can be reached again after a restart, once you are signed in. It starts minimized. It works once this PC is added to your server.", start)));
        }
        if (core.UpdatesSupported)
        {
            var automatic = new ToggleSwitch { IsOn = core.UpdateAutomatic, OnContent = "", OffContent = "", MinWidth = 0 };
            AutomationProperties.SetName(automatic, "Update automatically");
            automatic.Toggled += (_, _) => core.SetAutomaticUpdates(automatic.IsOn);
            string state = core.UpdateState;
            string title = state switch
            {
                "checking" => "Looking for a new version…",
                "current" => "Remvanta is up to date",
                "downloading" => $"Downloading version {core.UpdateVersion}…",
                "ready" => $"Version {core.UpdateVersion} is ready",
                "installed" => "Starting again…",
                "manual" => $"Version {core.UpdateVersion} is available",
                "failed" => "Could not look for a new version",
                _ => "Updates",
            };
            string detail = state switch
            {
                "ready" => "Restart Remvanta to finish. Sessions that are open will end.",
                "manual" => "This copy of Remvanta cannot replace itself. Get the new version from the download page.",
                "failed" => core.UpdateError,
                _ => $"This is version {CoreModel.AppVersion}.",
            };
            var action = new Button
            {
                Content = state == "ready" ? "Restart to update" : state == "manual" ? "Open the download page" : "Check for updates",
                IsEnabled = state is not ("checking" or "downloading" or "installed"),
            };
            action.Click += (_, _) =>
            {
                if (state == "ready") core.RestartToUpdate();
                else if (state == "manual") Ui.OpenInBrowser(CoreModel.ReleasePage);
                else core.CheckForUpdates();
            };
            parts.Add(Ui.Card(
                Ui.Row("Update automatically", "Looks for a new version once a day and downloads it. Remvanta restarts only when you say so.", automatic),
                Ui.Row(title, detail, action)));
        }
        if (core.LogFile.Length > 0)
        {
            // Explorer opens the folder with the file selected. The log holds no passwords or keys.
            parts.Add(Ui.Card(Ui.LinkRow("Show log file", null, false, () =>
            {
                try { System.Diagnostics.Process.Start("explorer.exe", "/select,\"" + core.LogFile + "\""); } catch { }
            })));
        }
        parts.Add(Ui.Card(Ui.LinkRow("About Remvanta", null, false, () => window.Show("about"))));
        return Ui.Page(parts.ToArray());
    }

    private static UIElement Back(string to, string title, Action back)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
        var button = new Button { Content = new FontIcon { Glyph = "\uE72B", FontSize = 14 } };
        AutomationProperties.SetName(button, $"Back to {to}");
        button.Click += (_, _) => back();
        row.Children.Add(button);
        row.Children.Add(Ui.Heading(title));
        return row;
    }

    public static UIElement Account(CoreModel core, MainWindow window)
    {
        var parts = new List<UIElement> { Back("Settings", "Account", () => window.Show("settings")) };
        if (core.SignedIn)
        {
            var rows = new List<UIElement>
            {
                Ui.Row("Name", null, Ui.Text(core.UserName, secondary: true)),
                Ui.Row("Username", null, Ui.Text(core.UserLogin, secondary: true)),
            };
            if (core.UserEmail.Length > 0) rows.Add(Ui.Row("Email", null, Ui.Text(core.UserEmail, secondary: true)));
            string role = core.UserRole.Length > 0 ? char.ToUpperInvariant(core.UserRole[0]) + core.UserRole[1..] : "";
            rows.Add(Ui.Row("Role", null, Ui.Text(role, secondary: true)));
            parts.Add(Ui.Card(rows.ToArray()));
            parts.Add(Ui.Text("Your password, two-step sign-in and passkeys are managed on your server's web page.", 12, secondary: true));
            parts.Add(Ui.Card(
                Ui.LinkRow("Open my account in the browser", null, true, () => Ui.OpenInBrowser(core.Server.TrimEnd('/') + "/account")),
                Ui.LinkRow("Sign out", null, false, core.SignOut)));
            parts.Add(Ui.Text("Signing out removes this app's access to your account. This PC stays added to the server.", 12, secondary: true));
        }
        else
        {
            parts.Add(Ui.Text("Sign-in happens in your browser, on your server's own page. This app never sees your password.", secondary: true));
            parts.Add(Primary(core.SigningIn ? "Waiting for your browser…" : "Sign in", !core.SigningIn, core.SignIn));
        }
        parts.Add(Ui.Card(
            Ui.Row("Server", null, Ui.Text(core.Server, secondary: true)),
            Ui.LinkRow("Use another server…", null, false, () => ConfirmForget(core, window))));
        parts.Add(Ui.Text("Accounts are created and deleted by the owner of your server, in its web console.", 12, secondary: true));
        return Ui.Page(parts.ToArray());
    }

    private static async void ConfirmForget(CoreModel core, MainWindow window)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = window.Content.XamlRoot,
            Title = "Use another server?",
            Content = Ui.Text("This signs you out and removes this PC from the current server. You then enter the new server's address."),
            PrimaryButtonText = "Sign out and remove this PC",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
        };
        if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;
        core.ForgetServer();
        window.Show("devices");
    }

    // ------------------------------------------------------------ about

    // A row without a destination is not shown.
    private const string HelpUrl = "https://github.com/Fahed-Alhammadi/Remvanta#readme";
    private const string FeedbackUrl = "https://github.com/Fahed-Alhammadi/Remvanta/issues";
    private const string WebsiteUrl = "https://fahed-alhammadi.github.io/Remvanta/";
    private const string SourceUrl = "https://github.com/Fahed-Alhammadi/Remvanta";
    private const string PrivacyUrl = "https://fahed-alhammadi.github.io/Remvanta/privacy.html";

    public static UIElement About(MainWindow window)
    {
        // The brand panel.
        var version = new Button
        {
            Content = $"Version {CoreModel.AppVersion}",
            CornerRadius = new CornerRadius(14),
            Padding = new Thickness(12, 4, 12, 4),
            Background = new SolidColorBrush(Ui.Silver),
            Foreground = new SolidColorBrush(Ui.Graphite),
            BorderThickness = new Thickness(0),
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        AutomationProperties.SetHelpText(version, "Copies the version");
        version.Click += (_, _) =>
        {
            Ui.Copy(CoreModel.AppVersion);
            version.Content = "Copied";
        };
        TextBlock OnPanel(string text, double size, bool bold, Windows.UI.Color colour)
        {
            var block = Ui.Text(text, size, bold);
            block.Foreground = new SolidColorBrush(colour);
            block.HorizontalAlignment = HorizontalAlignment.Center;
            block.TextAlignment = TextAlignment.Center;
            return block;
        }
        var logo = Ui.Logo(72);
        logo.HorizontalAlignment = HorizontalAlignment.Center;
        var centre = new StackPanel { Spacing = 8, Padding = new Thickness(20, 26, 20, 26) };
        centre.Children.Add(logo);
        centre.Children.Add(OnPanel("Remvanta", 28, true, Microsoft.UI.Colors.White));
        centre.Children.Add(OnPanel("Your devices. Anywhere.", 14, false, Ui.Silver));
        centre.Children.Add(version);
        centre.Children.Add(OnPanel("Developed by Fahed Alhammadi", 12, false, Ui.Silver));
        // The mark itself, large and faint, as the panel's motif.
        var motif = Ui.Logo(200);
        motif.Opacity = 0.05;
        motif.HorizontalAlignment = HorizontalAlignment.Right;
        motif.VerticalAlignment = VerticalAlignment.Center;
        motif.Margin = new Thickness(0, 0, 36, 0);
        AutomationProperties.SetAccessibilityView(motif, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        var gradient = new LinearGradientBrush { StartPoint = new Windows.Foundation.Point(0, 0), EndPoint = new Windows.Foundation.Point(1, 0) };
        gradient.GradientStops.Add(new GradientStop { Color = Ui.Graphite, Offset = 0 });
        gradient.GradientStops.Add(new GradientStop { Color = Ui.GraphiteRaised, Offset = 1 });
        var inside = new Grid();
        inside.Children.Add(motif);
        inside.Children.Add(centre);
        var panel = new Border { CornerRadius = new CornerRadius(24), Background = gradient, Child = inside };

        var parts = new List<UIElement> { Back("Settings", "About Remvanta", () => window.Show("settings")), panel };
        void Section(string title, params (string Title, string? Value, bool Browser, string Target)[] rows)
        {
            var shown = rows.Where(r => r.Target.Length > 0).ToList();
            if (shown.Count == 0) return;
            parts.Add(Ui.Heading(title, 15));
            parts.Add(Ui.Card(shown.Select(r => (UIElement)Ui.LinkRow(r.Title, r.Value, r.Browser, () =>
            {
                if (r.Browser) Ui.OpenInBrowser(r.Target);
                else window.Show(r.Target);
            })).ToArray()));
        }
        Section("Support", ("Help and documentation", null, true, HelpUrl), ("Send feedback", null, true, FeedbackUrl));
        Section("Project", ("Official website", null, true, WebsiteUrl), ("Source code", null, true, SourceUrl),
            ("What's new", null, false, "text:CHANGELOG.md:What's new"));
        Section("Legal", ("Privacy policy", null, true, PrivacyUrl), ("Software license", "MIT", false, "text:LICENSE.txt:Software license"),
            ("Third-party licenses", null, false, "text:third-party.txt:Third-party licenses"));
        var footer = Ui.Text($"© {DateTime.Now.Year} Fahed Alhammadi", 12, secondary: true);
        footer.HorizontalAlignment = HorizontalAlignment.Center;
        parts.Add(footer);
        return Ui.Page(parts.ToArray());
    }

    public static UIElement TextPage(MainWindow window, string file, string title)
    {
        var text = Ui.Text(Ui.LegalText(file), 13);
        text.IsTextSelectionEnabled = true;
        if (file.EndsWith(".txt", StringComparison.Ordinal)) text.FontFamily = new FontFamily("Cascadia Mono, Consolas");
        return Ui.Page(Back("About", title, () => window.Show("about")), text);
    }
}
