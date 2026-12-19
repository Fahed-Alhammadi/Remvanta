// The computer's TPM as the home of this PC's device key.
//
// The key is made inside the TPM (Windows' "Microsoft Platform Crypto Provider") and cannot
// be exported, by this app or anything else. What the core keeps is only the key's name.
// The key belongs to this Windows user account and may be used without asking the person:
// sessions also start while nobody is here.
//
// A PC without a TPM, or whose TPM cannot make a P-256 signing key, gives no key here, and
// the core then keeps the key in a file that only this user account can read. The app says
// which of the two it is.
//
// NEVER RUN: written without a Windows computer. See apps/windows/README.md.
using System;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;

namespace Remvanta.Core;

internal static unsafe class HardwareKey
{
#if REMVANTA_DEV
    private const string Prefix = "Remvanta Dev device key ";
#else
    private const string Prefix = "Remvanta device key ";
#endif

    /// Call once, before the engine starts.
    public static void Install() => Native.remvanta_set_key_store(&Run, IntPtr.Zero);

    /// The four operations of `remvanta_key_fn` (remvanta_core.h).
    [UnmanagedCallersOnly(CallConvs = new[] { typeof(CallConvCdecl) })]
    private static int Run(IntPtr context, int operation, byte* handle, nuint handleLength, byte* message, nuint messageLength, byte* output, nuint capacity)
    {
        try
        {
            string name = handle == null ? "" : Encoding.UTF8.GetString(handle, (int)handleLength);
            byte[] result;
            switch (operation)
            {
                case 1:
                {
                    // Every key gets its own name, so nothing is shared with another installation.
                    name = Prefix + Guid.NewGuid().ToString("D");
                    var options = new CngKeyCreationParameters
                    {
                        Provider = CngProvider.MicrosoftPlatformCryptoProvider,
                        ExportPolicy = CngExportPolicies.None,
                        KeyUsage = CngKeyUsages.Signing,
                    };
                    using var made = CngKey.Create(CngAlgorithm.ECDsaP256, name, options);
                    result = Encoding.UTF8.GetBytes(name);
                    break;
                }
                case 2:
                {
                    if (!name.StartsWith(Prefix, StringComparison.Ordinal)) return -1;
                    using var key = CngKey.Open(name, CngProvider.MicrosoftPlatformCryptoProvider);
                    using var ecdsa = new ECDsaCng(key);
                    ECPoint point = ecdsa.ExportParameters(false).Q;
                    if (point.X is not { Length: 32 } x || point.Y is not { Length: 32 } y) return -1;
                    result = new byte[65];
                    result[0] = 4;
                    x.CopyTo(result, 1);
                    y.CopyTo(result, 33);
                    break;
                }
                case 3:
                {
                    if (!name.StartsWith(Prefix, StringComparison.Ordinal)) return -1;
                    using var key = CngKey.Open(name, CngProvider.MicrosoftPlatformCryptoProvider);
                    using var ecdsa = new ECDsaCng(key);
                    var data = message == null ? ReadOnlySpan<byte>.Empty : new ReadOnlySpan<byte>(message, (int)messageLength);
                    // r then s, 32 bytes each, over SHA-256 of the message.
                    result = ecdsa.SignData(data, HashAlgorithmName.SHA256, DSASignatureFormat.IeeeP1363FixedFieldConcatenation);
                    break;
                }
                case 4:
                {
                    if (!name.StartsWith(Prefix, StringComparison.Ordinal)) return -1;
                    using var key = CngKey.Open(name, CngProvider.MicrosoftPlatformCryptoProvider);
                    key.Delete();
                    result = Array.Empty<byte>();
                    break;
                }
                default:
                    return -1;
            }
            if (output == null || (nuint)result.Length > capacity) return -1;
            result.CopyTo(new Span<byte>(output, result.Length));
            return result.Length;
        }
        catch (Exception)
        {
            // No TPM, a TPM without P-256, a key that is gone: the core falls back or enrolls again.
            return -1;
        }
    }
}
