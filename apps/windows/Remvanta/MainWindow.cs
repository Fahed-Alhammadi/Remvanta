// The main window: a navigation bar on the left and one page at a time.
using System;
using System.Collections.Generic;
using System.Linq;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Remvanta.Core;
using Remvanta.Pages;
using Windows.Graphics;

namespace Remvanta;

public sealed class MainWindow : Window
{
    private readonly CoreModel core = CoreModel.Shared;
    private readonly NavigationView navigation = new();
    private readonly InfoBar error = new() { Severity = InfoBarSeverity.Error, IsOpen = false };
    // A new version is downloaded and checked: offer the restart, never do it unasked.
    private readonly InfoBar update = new() { Severity = InfoBarSeverity.Success, IsOpen = false, IsClosable = false };
    private readonly ContentControl content = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch };
    private readonly Dictionary<string, SessionWindow> sessions = new();
    /// Which page is shown: devices, thisPc, settings, account, about, or text:<file>:<title>.
    private string page = "devices";
    private bool autoConnected;
    private string shown = "";
    private bool closingConfirmed;

    public MainWindow()
    {
        Title = Ui.AppName;
        AppWindow.Resize(new SizeInt32(1040, 720));
        AppWindow.SetIcon(Ui.AssetPath("remvanta.ico"));

        navigation.IsBackButtonVisible = NavigationViewBackButtonVisible.Collapsed;
        navigation.IsSettingsVisible = false;
        navigation.PaneDisplayMode = NavigationViewPaneDisplayMode.Left;
        navigation.OpenPaneLength = 220;
        navigation.MenuItems.Add(new NavigationViewItem { Content = "Devices", Tag = "devices", Icon = new FontIcon { Glyph = "\uE977" } });
        navigation.MenuItems.Add(new NavigationViewItem { Content = "This PC", Tag = "thisPc", Icon = new FontIcon { Glyph = "\uE7F4" } });
        navigation.FooterMenuItems.Add(new NavigationViewItem { Content = "Settings", Tag = "settings", Icon = new FontIcon { Glyph = "\uE713" } });
        navigation.SelectionChanged += (_, args) =>
        {
            if (args.SelectedItem is NavigationViewItem { Tag: string tag } && Section(page) != tag) Show(tag);
        };

        var layout = new Grid();
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        layout.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        error.CloseButtonClick += (_, _) => core.ClearError();
        var restart = new Button { Content = "Restart to update" };
        restart.Click += (_, _) => core.RestartToUpdate();
        update.ActionButton = restart;
        // Both bars share the first row, one under the other.
        var bars = new StackPanel();
        bars.Children.Add(update);
        bars.Children.Add(error);
        layout.Children.Add(bars);
        Grid.SetRow(content, 1);
        layout.Children.Add(content);
        navigation.Content = layout;
        Content = navigation;

        core.Changed += Render;
        core.ControllerSessionOpened += id =>
        {
            var window = new SessionWindow(id);
            sessions[id] = window;
            window.Closed += (_, _) => sessions.Remove(id);
            window.Activate();
        };
        Closed += OnClosed;
        navigation.Loaded += (_, _) => Render();

        if (CoreModel.DevOption("OPEN_PANE") is { Length: > 0 } wanted) page = wanted;
        if (CoreModel.DevOption("OPEN_PAGE") == "about") page = "about";
        Render();

        // The device list is refreshed while the window is open.
        var timer = DispatcherQueue.CreateTimer();
        timer.Interval = TimeSpan.FromSeconds(10);
        timer.Tick += (_, _) =>
        {
            if (core.SignedIn && core.Enrolled) core.RefreshDevices();
        };
        timer.Start();
    }

    private static string Section(string page) => page is "devices" or "thisPc" ? page : "settings";

    public void Show(string name)
    {
        page = name;
        Render();
    }

    private void Render()
    {
        error.Message = core.Error;
        error.IsOpen = core.Error.Length > 0;
        update.Message = $"Version {core.UpdateVersion} of Remvanta is ready. Open sessions end when it restarts.";
        update.IsOpen = core.UpdateState == "ready";
        bool ready = core.Loaded && core.Server.Length > 0;
        // The navigation bar refuses this before it is on screen ("Element not found"), which
        // stopped 0.1.0 when it started. Its Loaded event renders again.
        if (navigation.IsLoaded && navigation.IsPaneVisible != ready) navigation.IsPaneVisible = ready;
        if (ready)
        {
            var wanted = navigation.MenuItems.Concat(navigation.FooterMenuItems).OfType<NavigationViewItem>().First(i => (string)i.Tag == Section(page));
            if (!ReferenceEquals(navigation.SelectedItem, wanted)) navigation.SelectedItem = wanted;
        }
        // A page is built again only when something it shows has changed, so that focus and
        // scrolling stay where they are while nothing happens.
        string now = string.Join('\u001f', page, core.Failed, core.Loaded, core.Server, core.Organization, core.Enrolled, core.DeviceName,
            core.VerificationCode, core.KeyProtection, core.SignedIn, core.Online, core.Hosting, core.Unattended, core.UserName, core.UserLogin, core.UserEmail, core.UserRole,
            core.SigningIn, core.Enrolling, core.NeedsEnrollmentCode, core.DevicesLoaded, core.UpdateState, core.UpdateVersion, core.UpdateError, core.UpdateAutomatic,
            string.Join('|', core.Devices.Select(d => $"{d.Id}:{d.Name}:{d.Status}:{d.UnattendedEnabled}:{d.OffersClipboard}:{d.OffersFiles}:{d.OffersAudio}")));
        if (now != shown)
        {
            shown = now;
            Build();
        }

        // A development build can start a session by itself, for tests.
        if (!autoConnected && CoreModel.DevOption("AUTOCONNECT") is { Length: > 0 } target && core.Devices.Any(d => d.Id == target && d.IsOnline))
        {
            autoConnected = true;
            core.Connect(target, CoreModel.DevOption("AUTOCONTROL") == "1");
        }
    }

    private void Build()
    {
        bool ready = core.Loaded && core.Server.Length > 0;
        content.Content = core.Failed ? Views.Broken()
            : !core.Loaded ? null
            : !ready ? Views.Setup(core)
            : page switch
            {
                "thisPc" => Views.ThisPc(core, this),
                "settings" => Views.Settings(core, this),
                "account" => Views.Account(core, this),
                "about" => Views.About(this),
                _ when page.StartsWith("text:", StringComparison.Ordinal) => Views.TextPage(this, page.Split(':')[1], page.Split(':')[2]),
                _ => Views.Devices(core, this),
            };
    }

    /// Closing the app ends its sessions, so ask first.
    private async void OnClosed(object sender, WindowEventArgs args)
    {
        if (closingConfirmed || (sessions.Count == 0 && !core.HostSessions.Any()))
        {
            foreach (var window in sessions.Values.ToList()) window.Close();
            return;
        }
        args.Handled = true;
        var dialog = new ContentDialog
        {
            XamlRoot = Content.XamlRoot,
            Title = "Close Remvanta and end the session?",
            Content = "A session is in progress. Closing Remvanta ends it.",
            PrimaryButtonText = "End the session and close",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
        };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary)
        {
            closingConfirmed = true;
            Close();
        }
    }
}
