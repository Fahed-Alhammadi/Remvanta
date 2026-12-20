using System;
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
        UnhandledException += (_, args) =>
        {
            CrashLog.Write(args.Message);
            CrashLog.Write(args.Exception);
        };
        AppDomain.CurrentDomain.UnhandledException += (_, args) => CrashLog.Write(args.ExceptionObject as Exception);
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        // The interface is built in C# (the Pages folder): this file and App.xaml are the only XAML.
        try
        {
            CrashLog.Step("launched");
            CoreModel.Shared.Start();
            CrashLog.Step("core started");
            window = new MainWindow();
            CrashLog.Step("main window made");
            hosting = new HostingWindows();
            CrashLog.Step("hosting windows made");
        }
        catch (Exception exception)
        {
            CrashLog.Write(exception);
            throw;
        }
        var banners = hosting;
        window.Closed += (_, args) =>
        {
            // The window asked "end the session?" and stays open until that is answered.
            if (args.Handled) return;
            // Ends any open session and tells the other computer.
            banners.Close();
            CoreModel.Shared.Stop();
        };
        window.Activate();
        CrashLog.Step("activated");
        // Started by Windows at sign-in: the window stays out of the way until it is wanted.
        if (StartWithWindows.StartedInBackground && window.AppWindow.Presenter is Microsoft.UI.Windowing.OverlappedPresenter presenter) presenter.Minimize();
    }
}
