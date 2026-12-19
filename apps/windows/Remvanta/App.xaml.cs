using System;
using System.IO;
using Microsoft.UI.Xaml;
using Remvanta.Core;

namespace Remvanta;

public partial class App : Application
{
    private MainWindow? window;
    private HostingWindows? hosting;

    public App()
    {
        InitializeComponent();
        UnhandledException += (_, args) => LogCrash(args.Exception);
        AppDomain.CurrentDomain.UnhandledException += (_, args) => LogCrash(args.ExceptionObject as Exception);
    }

    /// Why the app stopped, for the person who has to find out: crash.log in the app's own
    /// data folder. It stays on this PC and is never sent anywhere.
    internal static void LogCrash(Exception? exception)
    {
        try
        {
            Directory.CreateDirectory(CoreModel.StateFolder);
            File.AppendAllText(Path.Combine(CoreModel.StateFolder, "crash.log"),
                $"{DateTimeOffset.Now:u} {Ui.AppName} {CoreModel.AppVersion}\n{exception}\n\n");
        }
        catch (Exception)
        {
            // Nothing more can be done here.
        }
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        // The interface is built in C# (the Pages folder): this file and App.xaml are the only XAML.
        try
        {
            CoreModel.Shared.Start();
            window = new MainWindow();
            hosting = new HostingWindows();
        }
        catch (Exception exception)
        {
            LogCrash(exception);
            throw;
        }
        var banners = hosting;
        window.Closed += (_, _) =>
        {
            // Ends any open session and tells the other computer.
            banners.Close();
            CoreModel.Shared.Stop();
        };
        window.Activate();
    }
}
