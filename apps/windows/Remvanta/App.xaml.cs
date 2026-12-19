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
        UnhandledException += (_, args) => CrashLog.Write(args.Exception);
        AppDomain.CurrentDomain.UnhandledException += (_, args) => CrashLog.Write(args.ExceptionObject as Exception);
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
            CrashLog.Write(exception);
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
