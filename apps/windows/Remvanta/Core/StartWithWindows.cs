using System;
using System.IO;
using Microsoft.Win32;

namespace Remvanta.Core;

/// <summary>
/// Starts Remvanta when this user signs in to Windows, so that the PC can be reached again
/// after a restart without anyone opening the app. It is the value "Remvanta" under the
/// user's Run key, which Windows also lists under Startup apps.
///
/// Only an installed app registers itself. A development build, or the app run from a
/// folder, never writes or removes the value: it belongs to the installed app.
/// </summary>
public static class StartWithWindows
{
    private const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string SettingsKey = @"Software\Remvanta";
    private const string Name = "Remvanta";

    public static bool Supported
    {
        get
        {
#if REMVANTA_DEV
            return false;
#else
            // The installer puts uninstall.exe next to the app.
            return File.Exists(Path.Combine(AppContext.BaseDirectory, "uninstall.exe"));
#endif
        }
    }

    /// <summary>The switch in Settings. On until the person turns it off.</summary>
    public static bool Wanted
    {
        get
        {
            try
            {
                using var key = Registry.CurrentUser.OpenSubKey(SettingsKey);
                return key?.GetValue("StartWithWindows") is not int value || value != 0;
            }
            catch (Exception)
            {
                return true;
            }
        }
    }

    public static void Set(bool on, bool enrolled)
    {
        try
        {
            using var key = Registry.CurrentUser.CreateSubKey(SettingsKey);
            key.SetValue("StartWithWindows", on ? 1 : 0, RegistryValueKind.DWord);
        }
        catch (Exception)
        {
            // The switch shows the old value again; nothing else depends on it.
        }
        Apply(enrolled);
    }

    /// <summary>Registers once this PC is added to a server, and removes the value when it is not, or the switch is off.</summary>
    public static void Apply(bool enrolled)
    {
        if (!Supported) return;
        try
        {
            using var run = Registry.CurrentUser.CreateSubKey(RunKey);
            string? exe = Environment.ProcessPath;
            if (Wanted && enrolled && exe is not null)
            {
                string command = $"\"{exe}\" --background";
                if (run.GetValue(Name) as string != command) run.SetValue(Name, command, RegistryValueKind.String);
            }
            else if (run.GetValue(Name) is not null)
            {
                run.DeleteValue(Name, throwOnMissingValue: false);
            }
        }
        catch (Exception)
        {
            // Without the value the app simply does not start by itself.
        }
    }

    /// <summary>True when Windows started the app at sign-in.</summary>
    public static bool StartedInBackground => Array.IndexOf(Environment.GetCommandLineArgs(), "--background") >= 0;
}
