// The app's one object between the Rust core and the windows.
//
// The core runs on its own threads and speaks JSON (docs/core-interface.md). Everything in
// this class is used on the UI thread: events are handed over through the dispatcher queue.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text.Json.Nodes;
using Microsoft.UI.Dispatching;

namespace Remvanta.Core;

/// Why the app stopped, for the person who has to find out: crash.log in the app's own data
/// folder. It stays on this PC and is never sent anywhere.
internal static class CrashLog
{
    private static readonly bool Steps = Environment.GetEnvironmentVariable("REMVANTA_START_LOG") == "1";

    /// With REMVANTA_START_LOG=1 the app notes what it is doing in start.log, next to crash.log,
    /// to find where a start stops when Windows ends the app without saying why.
    public static void Step(string what)
    {
        if (!Steps) return;
        try
        {
            Directory.CreateDirectory(CoreModel.StateFolder);
            File.AppendAllText(Path.Combine(CoreModel.StateFolder, "start.log"), $"{DateTimeOffset.Now:HH:mm:ss.fff} {what}\n");
        }
        catch (Exception)
        {
            // Only a note.
        }
    }

    public static void Write(string what) => Write(new InvalidOperationException(what));

    public static void Write(Exception? exception)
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
}

public sealed record Device(string Id, string Name, string Status, bool UnattendedEnabled = false, bool OffersClipboard = false, bool OffersFiles = false, bool OffersAudio = false)
{
    public bool IsOnline => Status == "ONLINE";
    public string StatusText => Status switch
    {
        "ONLINE" => "Online",
        "BUSY" => "In a session",
        "NEEDS_PERMISSION" => "Needs permission on that device",
        "UPDATE_REQUIRED" => "Needs an update",
        _ => "Offline",
    };
}

/// One screen of the other computer. The system's name for it may be empty, so it is
/// labelled by its place in the list.
public sealed record RemoteDisplay(string Id, string Name, int Place)
{
    public string Label => Name.Length == 0 ? $"Screen {Place}" : $"Screen {Place} ({Name})";
}

public sealed record SessionRequest(string SessionId, string UserName, string ControllerName, bool AsksControl, DateTimeOffset ExpiresAt, bool AsksClipboard = false, bool AsksFiles = false, bool FromBrowser = false, bool AsksAudio = false);

/// One file going to or coming from the other computer.
public sealed class FileTransfer
{
    public string Id = "";
    public bool Receiving;
    public string Name = "";
    public long Size;
    public long Done;
    /// offered, active, done, failed or cancelled.
    public string State = "";
    public string Error = "";
    public string Path = "";

    public bool IsOpen => State is "offered" or "active";

    public static string SizeText(long bytes) => bytes switch
    {
        >= 1 << 30 => $"{bytes / (double)(1 << 30):0.##} GB",
        >= 1 << 20 => $"{bytes / (double)(1 << 20):0.#} MB",
        >= 1 << 10 => $"{bytes / (double)(1 << 10):0} KB",
        _ => $"{bytes} bytes",
    };

    public string StatusText(string peer) => State switch
    {
        "offered" => Receiving ? $"{(peer.Length > 0 ? peer : "The other computer")} wants to send you this file ({SizeText(Size)})" : "Waiting for the other computer",
        "active" => $"{SizeText(Done)} of {SizeText(Size)}",
        "done" => Receiving ? "Saved in the Remvanta folder in Downloads" : "Sent",
        "cancelled" => "Cancelled",
        _ => ErrorText(Error),
    };

    public static string ErrorText(string code) => code switch
    {
        "not_allowed" => "This session may not pass files.",
        "not_ready" => "The connection is not ready yet. Try again in a moment.",
        "not_found" or "not_a_file" or "changed" => "The file could not be read.",
        "bad_name" => "The file's name cannot be used on the other computer.",
        "too_large" => "The file is too large. 1 GB is the most.",
        "session_limit" => "This session has reached its limit of 5 GB.",
        "busy" => "Two files are already on their way. Wait for one to finish.",
        "disk" => "The file could not be saved on the receiving computer.",
        "no_space" => "The receiving computer does not have enough free space.",
        "checksum" or "bad_data" => "The file arrived damaged and was removed.",
        "refused" => "The other computer did not take the file.",
        _ => "The file could not be sent.",
    };
}

public sealed class SessionInfo
{
    public string Id = "";
    public string Role = "";
    public string State = "";
    public string PeerDeviceId = "";
    public string PeerName = "";
    public string VerificationCode = "";
    public string Trust = "";
    public string KeyProtection = "";
    public List<string> Capabilities = new();
    public string Route = "";
    public string Reason = "";
    /// Nobody at the host approved this session; its own switch allowed it.
    public bool Unattended;
    /// What the last clipboard transfer did, in words. Never the text itself.
    public string ClipboardNote = "";
    /// Controller: the other computer's screens, in its own order. Empty when it offers no choice.
    public List<RemoteDisplay> Displays = new();
    /// The id of the screen that is shared now.
    public string CurrentDisplay = "";
    /// Files on their way or finished in this session, oldest first.
    public readonly List<FileTransfer> Transfers = new();
    /// Why the last file could not be offered, in words.
    public string FileNote = "";

    public bool IsHost => Role == "host";
    public bool IsLive => State is "connected" or "reconnecting";
    public bool CanControl => Capabilities.Contains("control");
    public bool CanUseClipboard => Capabilities.Contains("clipboard");
    public bool CanPassFiles => Capabilities.Contains("files");
    public bool CanHear => Capabilities.Contains("audio");
    /// Controller: the other computer's sound is not played here for now.
    public bool Muted;

    public string TrustText => !IsLive ? "Not connected" : Trust == "verified" ? "Encrypted · Verified" : "Encrypted · Not yet verified";

    public string RouteText => Route switch
    {
        "direct" => "Direct connection",
        "relay" => "Through your server's relay",
        _ => "",
    };

    public string EndText => Reason switch
    {
        "declined" or "denied" => "The request was declined.",
        "approval_timeout" or "expired" => "Nobody answered the request in time.",
        "peer_unverified" => "Identity could not be verified. Connection stopped.",
        "unattended_refused" => "That computer refused a connection that nobody there approved.",
        "permission_missing" => "The remote computer needs permission to share its screen.",
        "capture_failed" => "The other computer could not capture its screen.",
        "unattended_off" => "Connections with nobody there were turned off on that computer.",
        "unenrolled" => "That computer was removed from the server.",
        "unknown" => "The session ended for a reason this version does not know.",
        "connection_failed" => "Could not establish a secure connection.",
        "connection_lost" => "The connection was lost.",
        "lease_expired" => "The connection to your server was lost, so the session was stopped.",
        "revoked" or "device_revoked" or "policy_changed" or "access_removed" => "Access was removed, so the session was stopped.",
        "max_duration" => "The session reached its time limit.",
        _ => "The session ended.",
    };
}

public sealed unsafe class CoreModel
{
    public static CoreModel Shared { get; } = new();

    // ------------------------------------------------------------ what the windows show
    public bool Loaded { get; private set; }
    public bool Failed => engine == IntPtr.Zero;
    public string Server { get; private set; } = "";
    public string Organization { get; private set; } = "";
    public bool Enrolled { get; private set; }
    public string DeviceId { get; private set; } = "";
    public string DeviceName { get; private set; } = "";
    public string VerificationCode { get; private set; } = "";
    /// Where this PC's device key is kept: "hardware" (the TPM) or "software" (a file).
    public string KeyProtection { get; private set; } = "";
    /// The core's log file, for "Show log file". Empty when none is being written.
    public string LogFile { get; private set; } = "";
    public bool SignedIn { get; private set; }
    public bool Online { get; private set; }
    public bool Hosting { get; private set; }
    /// This PC may be reached while nobody is here to answer. Off unless turned on here.
    public bool Unattended { get; private set; }
    public string UserName { get; private set; } = "";
    public string UserLogin { get; private set; } = "";
    public string UserEmail { get; private set; } = "";
    public string UserRole { get; private set; } = "";
    public List<Device> Devices { get; private set; } = new();
    public bool DevicesLoaded { get; private set; }
    public List<SessionRequest> Requests { get; } = new();
    public Dictionary<string, SessionInfo> Sessions { get; } = new();
    public string Error { get; private set; } = "";
    public bool SigningIn { get; private set; }
    public bool Enrolling { get; private set; }
    public bool NeedsEnrollmentCode { get; private set; }

    public IEnumerable<SessionInfo> HostSessions => Sessions.Values.Where(s => s.IsHost && s.State != "ended").OrderBy(s => s.Id);
    public IEnumerable<Device> OtherDevices => Devices.Where(d => d.Id != DeviceId);

    /// Something above changed. Windows redraw what they show.
    public event Action? Changed;
    /// A session this computer controls has started: open its window.
    public event Action<string>? ControllerSessionOpened;
    public event Action<string>? SessionChanged;
    /// A new picture of a session: BGRA rows, as (session, width, height, stride, bytes).
    public event Action<string, int, int, int, byte[]>? Frame;

    public static string AppVersion
    {
        get
        {
            var version = typeof(CoreModel).Assembly.GetName().Version;
            return version is null ? "0.0.0" : $"{version.Major}.{version.Minor}.{version.Build}";
        }
    }

    public static string StateFolder
    {
        get
        {
#if REMVANTA_DEV
            // Only a development build can be pointed at another folder.
            var other = Environment.GetEnvironmentVariable("REMVANTA_STATE_DIR");
            if (!string.IsNullOrEmpty(other)) return other;
            const string name = "Remvanta Dev";
#else
            const string name = "Remvanta";
#endif
            return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), name);
        }
    }

    /// Where files received in a session are saved: a folder of its own inside Downloads.
    public static string ReceivedFolder
    {
        get
        {
#if REMVANTA_DEV
            // A test run keeps its files with its state, away from the real Downloads folder.
            var other = Environment.GetEnvironmentVariable("REMVANTA_STATE_DIR");
            if (!string.IsNullOrEmpty(other)) return Path.Combine(other, "Received");
            const string name = "Remvanta Dev";
#else
            const string name = "Remvanta";
#endif
            return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Downloads", name);
        }
    }

    /// A test option of a development build. Always empty in a release build.
    public static string DevOption(string name)
    {
#if REMVANTA_DEV
        return Environment.GetEnvironmentVariable("REMVANTA_" + name) ?? "";
#else
        return "";
#endif
    }

    private IntPtr engine;
    private GCHandle self;
    private DispatcherQueue? queue;
    private readonly object frameLock = new();
    private readonly HashSet<string> framePending = new();

    public void Start()
    {
        if (engine != IntPtr.Zero) return;
        queue = DispatcherQueue.GetForCurrentThread();
        try
        {
            if (Native.remvanta_abi_version() != Native.AbiVersion) return;
        }
        catch (DllNotFoundException)
        {
            return;
        }
        Directory.CreateDirectory(StateFolder);
        HardwareKey.Install();
        var config = new JsonObject
        {
            ["state_dir"] = StateFolder,
            ["platform"] = "windows",
            ["os_version"] = Environment.OSVersion.Version.ToString(),
            ["app_version"] = AppVersion,
            ["computer_name"] = Environment.MachineName,
            ["can_host"] = true,
            ["system_input"] = true,
            ["files_dir"] = ReceivedFolder,
        };
#if !REMVANTA_DEV
        // A development build never updates itself.
        config["updates"] = true;
#endif
        self = GCHandle.Alloc(this);
        engine = Native.remvanta_engine_start(config.ToJsonString(), GCHandle.ToIntPtr(self), &OnEvent, &OnFrame);
    }

    public void Stop()
    {
        if (engine == IntPtr.Zero) return;
        Native.remvanta_engine_stop(engine);
        engine = IntPtr.Zero;
        if (self.IsAllocated) self.Free();
    }

    // ------------------------------------------------------------ the core's threads

    [UnmanagedCallersOnly(CallConvs = new[] { typeof(CallConvCdecl) })]
    private static void OnEvent(IntPtr context, byte* json)
    {
        if (GCHandle.FromIntPtr(context).Target is not CoreModel model) return;
        string text = Marshal.PtrToStringUTF8((IntPtr)json) ?? "";
        model.queue?.TryEnqueue(() =>
        {
            try
            {
                if (JsonNode.Parse(text) is JsonObject parsed)
                {
                    CrashLog.Step("event " + (parsed["type"]?.ToString() ?? parsed["event"]?.ToString() ?? "?"));
                    model.Handle(parsed);
                    CrashLog.Step("event handled");
                }
            }
            catch (Exception exception)
            {
                // An error here ends the app without reaching its usual last-chance handler.
                CrashLog.Write(exception);
                throw;
            }
        });
    }

    [UnmanagedCallersOnly(CallConvs = new[] { typeof(CallConvCdecl) })]
    private static void OnFrame(IntPtr context, byte* sessionId, uint width, uint height, byte* bgra, uint stride)
    {
        if (GCHandle.FromIntPtr(context).Target is not CoreModel model) return;
        string id = new Guid(new ReadOnlySpan<byte>(sessionId, 16), bigEndian: true).ToString();
        lock (model.frameLock)
        {
            // One picture in the queue at a time: a slow screen skips pictures instead of falling behind.
            if (!model.framePending.Add(id)) return;
        }
        // Copied: the memory is only valid during this call.
        var copy = new byte[checked((int)(stride * height))];
        Marshal.Copy((IntPtr)bgra, copy, 0, copy.Length);
        bool queued = model.queue?.TryEnqueue(() =>
        {
            lock (model.frameLock) model.framePending.Remove(id);
            model.Frame?.Invoke(id, (int)width, (int)height, (int)stride, copy);
        }) ?? false;
        if (!queued)
        {
            lock (model.frameLock) model.framePending.Remove(id);
        }
    }

    // ------------------------------------------------------------ commands

    private void Send(JsonObject command)
    {
        if (engine != IntPtr.Zero) Native.remvanta_engine_send(engine, command.ToJsonString());
    }

    // The first page takes either the server's address, or the one line the console shows for
    // adding a computer: address, a # and a one-time code. The line also adds this computer and
    // lets the people of its group connect when nobody is here (This PC has the switch).
    public void SetServer(string url)
    {
        if (url.Contains('#'))
            Send(new JsonObject { ["cmd"] = "join", ["line"] = url.Trim(), ["name"] = "", ["unattended"] = true });
        else
            Send(new JsonObject { ["cmd"] = "set_server", ["url"] = url.Trim() });
    }

    public void ForgetServer()
    {
        Devices = new();
        DevicesLoaded = false;
        Send(new JsonObject { ["cmd"] = "forget_server" });
        Changed?.Invoke();
    }

    public void SignIn()
    {
        SigningIn = true;
        Send(new JsonObject { ["cmd"] = "sign_in" });
        Changed?.Invoke();
    }

    public void SignOut()
    {
        Devices = new();
        DevicesLoaded = false;
        Send(new JsonObject { ["cmd"] = "sign_out" });
        Changed?.Invoke();
    }

    public void AddThisPc(string name)
    {
        Enrolling = true;
        Send(new JsonObject { ["cmd"] = "add_this_device", ["name"] = name.Trim() });
        Changed?.Invoke();
    }

    public void Enroll(string code, string name)
    {
        Enrolling = true;
        Send(new JsonObject { ["cmd"] = "enroll", ["code"] = code.Trim(), ["name"] = name.Trim() });
        Changed?.Invoke();
    }

    public void RemoveThisPc() => Send(new JsonObject { ["cmd"] = "unenroll" });
    public void RefreshDevices() => Send(new JsonObject { ["cmd"] = "devices" });

    public void Connect(string deviceId, bool control, bool unattended = false, bool clipboard = false, bool files = false, bool audio = false)
    {
        var capabilities = new JsonArray("view");
        if (control) capabilities.Add("control");
        if (clipboard) capabilities.Add("clipboard");
        if (files) capabilities.Add("files");
        if (audio) capabilities.Add("audio");
        Send(new JsonObject { ["cmd"] = "connect", ["device_id"] = deviceId, ["capabilities"] = capabilities, ["unattended"] = unattended });
    }

    /// Controller: stop or resume playing the other computer's sound on this PC.
    public void SetMuted(string sessionId, bool muted)
    {
        Send(new JsonObject { ["cmd"] = "audio_mute", ["session_id"] = sessionId, ["muted"] = muted });
        if (!Sessions.TryGetValue(sessionId, out var info)) return;
        info.Muted = muted;
        SessionChanged?.Invoke(sessionId);
    }

    /// Controller: watch another screen of the other computer.
    public void SelectDisplay(string sessionId, string displayId) =>
        Send(new JsonObject { ["cmd"] = "display_select", ["session_id"] = sessionId, ["display_id"] = displayId });

    /// Clipboard text moves only when the person chooses one of these.
    public void ClipboardSend(string sessionId) => Send(new JsonObject { ["cmd"] = "clipboard_send", ["session_id"] = sessionId });
    public void ClipboardFetch(string sessionId) => Send(new JsonObject { ["cmd"] = "clipboard_fetch", ["session_id"] = sessionId });

    /// Files: the person chooses each one that leaves this PC.
    public void SendFile(string sessionId, string path) => Send(new JsonObject { ["cmd"] = "file_send", ["session_id"] = sessionId, ["path"] = path });
    public void AcceptFile(string sessionId, string transferId) =>
        Send(new JsonObject { ["cmd"] = "file_accept", ["session_id"] = sessionId, ["transfer_id"] = transferId });
    /// Stops a transfer, or declines an offered file.
    public void CancelFile(string sessionId, string transferId) =>
        Send(new JsonObject { ["cmd"] = "file_cancel", ["session_id"] = sessionId, ["transfer_id"] = transferId });

    public void ClearFinishedFiles(string sessionId)
    {
        if (!Sessions.TryGetValue(sessionId, out var info)) return;
        info.Transfers.RemoveAll(t => !t.IsOpen);
        info.FileNote = "";
        SessionChanged?.Invoke(sessionId);
    }

    public void Decide(string sessionId, bool approve, bool control, bool clipboard = false, bool files = false, bool audio = false)
    {
        var capabilities = new JsonArray();
        if (approve) capabilities.Add("view");
        if (approve && control) capabilities.Add("control");
        if (approve && clipboard) capabilities.Add("clipboard");
        if (approve && files) capabilities.Add("files");
        if (approve && audio) capabilities.Add("audio");
        Send(new JsonObject { ["cmd"] = "decide", ["session_id"] = sessionId, ["approve"] = approve, ["capabilities"] = capabilities });
        Requests.RemoveAll(r => r.SessionId == sessionId);
        Changed?.Invoke();
    }

    public void End(string sessionId) => Send(new JsonObject { ["cmd"] = "end", ["session_id"] = sessionId });

    public void EndAllHostSessions()
    {
        foreach (var session in HostSessions.ToList()) End(session.Id);
    }

    public void VerifyPeer(string deviceId) => Send(new JsonObject { ["cmd"] = "verify_peer", ["device_id"] = deviceId });
    public void SetHosting(bool enabled) => Send(new JsonObject { ["cmd"] = "set_hosting", ["enabled"] = enabled });
    // Where this app's own update stands (docs/core-interface.md, event `update`).
    public string UpdateState { get; private set; } = "idle";
    public string UpdateVersion { get; private set; } = "";
    public string UpdateError { get; private set; } = "";
    public bool UpdateAutomatic { get; private set; } = true;
#if REMVANTA_DEV
    public bool UpdatesSupported => false;
#else
    public bool UpdatesSupported => true;
#endif
    public void CheckForUpdates() => Send(new JsonObject { ["cmd"] = "update_check" });
    public void SetAutomaticUpdates(bool enabled) => Send(new JsonObject { ["cmd"] = "update_automatic", ["enabled"] = enabled });
    /// Runs the downloaded installer. The core ends this program; the installer starts the new version.
    public void RestartToUpdate() => Send(new JsonObject { ["cmd"] = "update_install" });
    public const string ReleasePage = "https://github.com/Fahed-Alhammadi/Remvanta/releases/latest";

    public void SetUnattended(bool enabled) => Send(new JsonObject { ["cmd"] = "set_unattended", ["enabled"] = enabled });

    /// Mouse and keyboard for the remote computer (contracts/control.md).
    public void Input(string sessionId, JsonObject input) =>
        Send(new JsonObject { ["cmd"] = "input", ["session_id"] = sessionId, ["input"] = input });

    public void ClearError()
    {
        Error = "";
        Changed?.Invoke();
    }

    // ------------------------------------------------------------ events

    private static string Text(JsonObject from, string key) => from[key] is JsonValue value && value.TryGetValue(out string? text) ? text ?? "" : "";
    private static long Whole(JsonObject from, string key) => from[key] is JsonValue value && value.TryGetValue(out long number) ? number : 0;
    private static bool Flag(JsonObject from, string key) => from[key] is JsonValue value && value.TryGetValue(out bool flag) && flag;

    private void Handle(JsonObject e)
    {
        switch (Text(e, "event"))
        {
            case "state":
            {
                bool wasReady = SignedIn && Enrolled && Online;
                Server = Text(e, "server");
                Organization = Text(e, "organization");
                Enrolled = Flag(e, "enrolled");
                StartWithWindows.Apply(Enrolled);
                DeviceId = Text(e, "device_id");
                DeviceName = Text(e, "device_name");
                VerificationCode = Text(e, "verification_code");
                KeyProtection = Text(e, "key_protection");
                LogFile = Text(e, "log_file");
                SignedIn = Flag(e, "signed_in");
                Online = Flag(e, "online");
                Hosting = Flag(e, "hosting");
                Unattended = Flag(e, "unattended");
                var user = e["user"] as JsonObject;
                UserLogin = user is null ? "" : Text(user, "username");
                UserName = user is null ? "" : Text(user, "display_name") is { Length: > 0 } shown ? shown : UserLogin;
                UserEmail = user is null ? "" : Text(user, "email");
                UserRole = user is null ? "" : Text(user, "role");
                Loaded = true;
                if (Enrolled) Enrolling = NeedsEnrollmentCode = false;
                if (SignedIn && user is not null) SigningIn = false;
                if (!wasReady && SignedIn && Enrolled && Online) RefreshDevices();
                break;
            }
            case "sign_in_url":
                // Sign-in happens in the person's own browser.
                _ = Windows.System.Launcher.LaunchUriAsync(new Uri(Text(e, "url")));
                return;
            case "devices":
                Devices = (e["items"] as JsonArray ?? new JsonArray())
                    .OfType<JsonObject>()
                    .Select(d => new Device(Text(d, "id"), Text(d, "name"), Text(d, "status"), Flag(d, "unattended_enabled"),
                        (d["capabilities"] as JsonArray ?? new JsonArray()).Any(c => c?.ToString() == "clipboard"),
                        (d["capabilities"] as JsonArray ?? new JsonArray()).Any(c => c?.ToString() == "files"),
                        (d["capabilities"] as JsonArray ?? new JsonArray()).Any(c => c?.ToString() == "audio")))
                    .OrderBy(d => d.Name, StringComparer.CurrentCultureIgnoreCase)
                    .ToList();
                DevicesLoaded = true;
                break;
            case "session_requested":
            {
                string id = Text(e, "session_id");
                Requests.RemoveAll(r => r.SessionId == id);
                bool control = (e["capabilities"] as JsonArray ?? new JsonArray()).Any(c => c?.ToString() == "control");
                var expires = DateTimeOffset.TryParse(Text(e, "expires_at"), out var parsed) ? parsed : DateTimeOffset.UtcNow.AddSeconds(60);
                bool clipboard = (e["capabilities"] as JsonArray ?? new JsonArray()).Any(c => c?.ToString() == "clipboard");
                bool files = (e["capabilities"] as JsonArray ?? new JsonArray()).Any(c => c?.ToString() == "files");
                bool audio = (e["capabilities"] as JsonArray ?? new JsonArray()).Any(c => c?.ToString() == "audio");
                Requests.Add(new SessionRequest(id, Text(e, "user_name"), Text(e, "controller_name"), control, expires, clipboard, files, Text(e, "controller_platform") == "browser", audio));
                break;
            }
            case "session":
            {
                string id = Text(e, "session_id");
                bool known = Sessions.TryGetValue(id, out var info);
                info ??= new SessionInfo { Id = id };
                // An "ended" event for a session that never got as far as roles has empty fields: keep what is known.
                if (Text(e, "role") is { Length: > 0 } role) info.Role = role;
                if (Text(e, "peer_device_id") is { Length: > 0 } peer) info.PeerDeviceId = peer;
                if (Text(e, "peer_name") is { Length: > 0 } name) info.PeerName = name;
                if (Text(e, "verification_code") is { Length: > 0 } code) info.VerificationCode = code;
                if (Text(e, "trust") is { Length: > 0 } trust) info.Trust = trust;
                if (Text(e, "key_protection") is { Length: > 0 } protection) info.KeyProtection = protection;
                if (e["capabilities"] is JsonArray { Count: > 0 } capabilities) info.Capabilities = capabilities.Select(c => c?.ToString() ?? "").ToList();
                info.State = Text(e, "state");
                info.Route = Text(e, "route");
                info.Reason = Text(e, "reason");
                if (Flag(e, "unattended")) info.Unattended = true;
                if (info.State == "ended")
                {
                    Requests.RemoveAll(r => r.SessionId == id);
                    // A host has no window for the session: nothing is left to show.
                    if (info.IsHost || (!known && info.Role.Length == 0)) Sessions.Remove(id);
                    else Sessions[id] = info;
                }
                else
                {
                    Sessions[id] = info;
                }
                if (!known && info.Role == "controller" && info.State != "ended") ControllerSessionOpened?.Invoke(id);
                SessionChanged?.Invoke(id);
                break;
            }
            case "file":
            {
                // One file transfer changed. The event never carries file contents.
                string id = Text(e, "session_id");
                if (!Sessions.TryGetValue(id, out var info)) return;
                string transferId = Text(e, "transfer_id");
                string name = Text(e, "name");
                if (transferId.Length == 0)
                {
                    // It could not even be offered.
                    info.FileNote = $"{(name.Length > 0 ? name : "The file")}: {FileTransfer.ErrorText(Text(e, "error"))}";
                }
                else
                {
                    var transfer = info.Transfers.FirstOrDefault(t => t.Id == transferId);
                    if (transfer is null)
                    {
                        transfer = new FileTransfer { Id = transferId };
                        info.Transfers.Add(transfer);
                    }
                    transfer.Receiving = Text(e, "direction") == "receiving";
                    transfer.Name = name;
                    transfer.Size = Whole(e, "size");
                    transfer.Done = Whole(e, "done");
                    transfer.State = Text(e, "state");
                    transfer.Error = Text(e, "error");
                    transfer.Path = Text(e, "path");
                    info.FileNote = "";
                }
                SessionChanged?.Invoke(id);
                break;
            }
            case "update":
                UpdateState = Text(e, "state");
                UpdateVersion = Text(e, "version");
                UpdateError = Text(e, "error");
                UpdateAutomatic = Flag(e, "automatic");
                Changed?.Invoke();
                break;
            case "displays":
            {
                string id = Text(e, "session_id");
                if (!Sessions.TryGetValue(id, out var info)) return;
                var displays = new List<RemoteDisplay>();
                if (e["displays"] is JsonArray list)
                {
                    foreach (var item in list)
                    {
                        if (item is JsonObject display) displays.Add(new RemoteDisplay(Text(display, "id"), Text(display, "name"), displays.Count + 1));
                    }
                }
                info.Displays = displays;
                info.CurrentDisplay = Text(e, "current");
                SessionChanged?.Invoke(id);
                break;
            }
            case "clipboard":
            {
                // What the last clipboard transfer did, in words. The event never carries the text.
                string id = Text(e, "session_id");
                if (!Sessions.TryGetValue(id, out var info)) return;
                string peer = info.PeerName.Length > 0 ? info.PeerName : "the other computer";
                string direction = Text(e, "direction");
                info.ClipboardNote = Text(e, "error") switch
                {
                    "" => direction switch
                    {
                        "sent" => $"Your clipboard text is now on {peer}.",
                        "received" => $"The clipboard text of {peer} is now on this PC.",
                        "written" => $"{peer} put text on this PC's clipboard.",
                        "read" => $"{peer} took the text on this PC's clipboard.",
                        _ => "",
                    },
                    "not_allowed" => "This session may not use the clipboard.",
                    "empty" => "This PC's clipboard has no text.",
                    "not_text" => $"The clipboard of {peer} has no text.",
                    "too_large" => "The text is too long. 64 KB is the most.",
                    "busy" => "Wait a moment and try again.",
                    _ => "The clipboard text could not be passed.",
                };
                SessionChanged?.Invoke(id);
                break;
            }
            case "error":
            {
                string code = Text(e, "code");
                SigningIn = false;
                bool wasEnrolling = Enrolling;
                Enrolling = false;
                // Only an owner or admin may add a device without a code.
                if (wasEnrolling && code is "FORBIDDEN" or "ACCESS_DENIED") NeedsEnrollmentCode = true;
                else if (code != "SIGNED_OUT") Error = Text(e, "message") is { Length: > 0 } message ? message : "Something went wrong.";
                break;
            }
            default:
                return;
        }
        Changed?.Invoke();
    }
}
