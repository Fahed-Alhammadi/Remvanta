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
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        // The interface is built in C# (the Pages folder): this file and App.xaml are the only XAML.
        CoreModel.Shared.Start();
        window = new MainWindow();
        hosting = new HostingWindows();
        window.Closed += (_, _) =>
        {
            // Ends any open session and tells the other computer.
            hosting.Close();
            CoreModel.Shared.Stop();
        };
        window.Activate();
    }
}
