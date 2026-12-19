// Small building blocks every page shares. Colours other than the brand's own come from
// the system theme, so the app follows light, dark and high contrast.
using System;
using System.IO;
using Microsoft.UI;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.ApplicationModel.DataTransfer;
using Windows.UI;

namespace Remvanta;

internal static class Ui
{
    /// The system's file chooser, owned by `window`. Returns the chosen path or nothing.
    public static async System.Threading.Tasks.Task<string?> PickFile(Microsoft.UI.Xaml.Window window)
    {
        var picker = new Windows.Storage.Pickers.FileOpenPicker { CommitButtonText = "Send" };
        picker.FileTypeFilter.Add("*");
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(window));
        var file = await picker.PickSingleFileAsync();
        return file?.Path;
    }

    public static readonly Color Graphite = Color.FromArgb(255, 0x17, 0x1B, 0x22);
    public static readonly Color GraphiteRaised = Color.FromArgb(255, 0x2A, 0x31, 0x3C);
    public static readonly Color Silver = Color.FromArgb(255, 0x9C, 0xA3, 0xAF);
    public static readonly Color Good = Color.FromArgb(255, 0x2E, 0x9E, 0x5B);
    public static readonly Color Warn = Color.FromArgb(255, 0xC7, 0x77, 0x00);
    public static readonly Color Bad = Color.FromArgb(255, 0xD6, 0x45, 0x45);
    public const double PageWidth = 620;

#if REMVANTA_DEV
    public const string AppName = "Remvanta Dev";
#else
    public const string AppName = "Remvanta";
#endif

    public static string AssetPath(string name) => Path.Combine(AppContext.BaseDirectory, "Assets", name);

    /// A resource of the system's look, by name. Asking the app's resources directly does not
    /// find the ones that differ between light, dark and high contrast (this stopped 0.1.0
    /// when it started), so the lists are searched here: the one for the theme in use first.
    public static object? Resource(string key) => Find(Application.Current.Resources, key, ThemeName());

    private static string ThemeName()
    {
        try
        {
            if (new Windows.UI.ViewManagement.AccessibilitySettings().HighContrast) return "HighContrast";
        }
        catch (Exception)
        {
            // Not known: use the theme.
        }
        // In the system's lists "Default" is the dark theme.
        return Application.Current.RequestedTheme == ApplicationTheme.Light ? "Light" : "Default";
    }

    private static object? Find(ResourceDictionary from, string key, string theme)
    {
        if (from.ThemeDictionaries.TryGetValue(theme, out var themed) && themed is ResourceDictionary list && list.TryGetValue(key, out var inTheme)) return inTheme;
        foreach (var merged in from.MergedDictionaries)
        {
            if (Find(merged, key, theme) is { } found) return found;
        }
        // Last: this list's own entries. Its own lookup also covers what the checks above cannot see.
        try
        {
            return from.TryGetValue(key, out var plain) ? plain : null;
        }
        catch (Exception)
        {
            return null;
        }
    }

    /// A colour of the system's look. A name the system does not know gives grey, never an error.
    public static Brush ThemeBrush(string key) => (Remvanta.Core.CrashLog.LeftOut("theme") ? null : Resource(key) as Brush) ?? new SolidColorBrush(Silver);

    /// The system's style for the main button of a page.
    public static Style? AccentButton => Remvanta.Core.CrashLog.LeftOut("accent") ? null : Resource("AccentButtonStyle") as Style;

    public static TextBlock Text(string text, double size = 14, bool bold = false, bool secondary = false) => new()
    {
        Text = text,
        FontSize = size,
        FontWeight = bold ? FontWeights.SemiBold : FontWeights.Normal,
        TextWrapping = TextWrapping.Wrap,
        Foreground = ThemeBrush(secondary ? "TextFillColorSecondaryBrush" : "TextFillColorPrimaryBrush"),
    };

    public static TextBlock Heading(string text, double size = 20)
    {
        var block = Text(text, size, bold: true);
        if (!Remvanta.Core.CrashLog.LeftOut("heading")) AutomationProperties.SetHeadingLevel(block, size >= 20 ? Microsoft.UI.Xaml.Automation.Peers.AutomationHeadingLevel.Level1 : Microsoft.UI.Xaml.Automation.Peers.AutomationHeadingLevel.Level2);
        return block;
    }

    /// The logo, exactly as it is on the website.
    public static Image Logo(double size) => new()
    {
        Source = new SvgImageSource(new Uri(AssetPath("remvanta.svg"))) { RasterizePixelWidth = size * 2, RasterizePixelHeight = size * 2 },
        Width = size,
        Height = size,
    };

    /// A coloured dot with its meaning in words. The words carry the meaning.
    public static StackPanel Status(string text, Color? colour)
    {
        var panel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
        panel.Children.Add(new Microsoft.UI.Xaml.Shapes.Ellipse
        {
            Width = 9,
            Height = 9,
            VerticalAlignment = VerticalAlignment.Center,
            Fill = colour is Color c ? new SolidColorBrush(c) : ThemeBrush("TextFillColorDisabledBrush"),
        });
        panel.Children.Add(Text(text, secondary: true));
        return panel;
    }

    /// A group of rows on the system's card surface.
    public static Border Card(params UIElement[] rows)
    {
        var stack = new StackPanel();
        foreach (var row in rows) stack.Children.Add(row);
        return new Border
        {
            Child = stack,
            CornerRadius = new CornerRadius(8),
            Background = ThemeBrush("CardBackgroundFillColorDefaultBrush"),
            BorderBrush = ThemeBrush("CardStrokeColorDefaultBrush"),
            BorderThickness = new Thickness(1),
        };
    }

    /// One row of a card: a title, an optional line under it, and something on the right.
    public static Grid Row(string title, string? detail = null, UIElement? trailing = null)
    {
        var grid = new Grid { Padding = new Thickness(16, 12, 16, 12), ColumnSpacing = 12, MinHeight = 48 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var texts = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Spacing = 2 };
        texts.Children.Add(Text(title));
        if (!string.IsNullOrEmpty(detail)) texts.Children.Add(Text(detail, 12, secondary: true));
        grid.Children.Add(texts);
        if (trailing is FrameworkElement element)
        {
            element.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(element, 1);
            grid.Children.Add(element);
        }
        return grid;
    }

    /// A row that opens something: a page inside the app (›) or the browser (↗).
    public static Button LinkRow(string title, string? value, bool browser, Action open)
    {
        var trailing = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10 };
        if (!string.IsNullOrEmpty(value)) trailing.Children.Add(Text(value, secondary: true));
        trailing.Children.Add(new FontIcon { Glyph = browser ? "\uE8A7" : "\uE76C", FontSize = 12, Foreground = ThemeBrush("TextFillColorSecondaryBrush") });
        var button = new Button
        {
            Content = Row(title, null, trailing),
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Padding = new Thickness(0),
            Background = new SolidColorBrush(Colors.Transparent),
            BorderThickness = new Thickness(0),
            MinHeight = 48,
        };
        AutomationProperties.SetName(button, string.IsNullOrEmpty(value) ? title : $"{title}, {value}");
        button.Click += (_, _) => open();
        return button;
    }

    /// The content of a page: scrolls, and stays at a readable width in a wide window.
    public static ScrollViewer Page(params UIElement[] parts)
    {
        var stack = new StackPanel { Spacing = 12, MaxWidth = PageWidth, Margin = new Thickness(24, 20, 24, 24), HorizontalAlignment = HorizontalAlignment.Center };
        stack.Width = double.NaN;
        foreach (var part in parts) stack.Children.Add(part);
        return new ScrollViewer { Content = stack, HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
    }

    public static void Copy(string text)
    {
        var package = new DataPackage();
        package.SetText(text);
        Clipboard.SetContent(package);
    }

    public static void OpenInBrowser(string url) => _ = Windows.System.Launcher.LaunchUriAsync(new Uri(url));

    /// A text the app carries with it, so it can be read offline (license, changelog, notices).
    public static string LegalText(string file)
    {
        try
        {
            return File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "legal", file));
        }
        catch (IOException)
        {
            return "This text is missing from this build.";
        }
    }
}
