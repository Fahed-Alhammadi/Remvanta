// The C interface of the Rust core (core/crates/ffi/include/remvanta_core.h).
using System;
using System.Runtime.InteropServices;
using System.Text;

namespace Remvanta.Core;

internal static unsafe partial class Native
{
    private const string Library = "remvanta_core";
    public const uint AbiVersion = 1;

    [LibraryImport(Library)]
    public static partial uint remvanta_abi_version();

    [LibraryImport(Library, StringMarshalling = StringMarshalling.Utf8)]
    public static partial IntPtr remvanta_engine_start(string configJson, IntPtr context,
        delegate* unmanaged[Cdecl]<IntPtr, byte*, void> onEvent,
        delegate* unmanaged[Cdecl]<IntPtr, byte*, uint, uint, byte*, uint, void> onFrame);

    [LibraryImport(Library)]
    public static partial void remvanta_set_key_store(
        delegate* unmanaged[Cdecl]<IntPtr, int, byte*, nuint, byte*, nuint, byte*, nuint, int> function, IntPtr context);

    [LibraryImport(Library, StringMarshalling = StringMarshalling.Utf8)]
    public static partial int remvanta_engine_send(IntPtr engine, string commandJson);

    [LibraryImport(Library)]
    public static partial void remvanta_engine_stop(IntPtr engine);

    [LibraryImport(Library)]
    private static partial int remvanta_key_from_windows(ushort scan, int extended, byte* output, nuint capacity);

    /// The control channel's name for a physical key ("KeyA"), or null when it has none.
    public static string? KeyName(uint scanCode, bool extended)
    {
        byte* buffer = stackalloc byte[40];
        int length = remvanta_key_from_windows((ushort)scanCode, extended ? 1 : 0, buffer, 40);
        return length > 0 ? Encoding.ASCII.GetString(buffer, length) : null;
    }
}
