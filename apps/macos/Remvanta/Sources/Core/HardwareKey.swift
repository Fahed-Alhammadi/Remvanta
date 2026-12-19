import CryptoKit
import Foundation
import Security

/// The Secure Enclave as the home of this Mac's device key.
///
/// The key is made inside the Secure Enclave and cannot be read out, by this app or anything
/// else. What the core keeps is a sealed copy that only this Mac's Secure Enclave can use, so
/// copying the app's files to another Mac copies no identity. Nothing is put in a keychain.
///
/// The key may be used without asking the person, once the Mac has been unlocked after it
/// started: sessions also start while nobody is here.
///
/// A Mac without a Secure Enclave does not install this, and the core keeps the key in a
/// file that only this user account can read. The app says which of the two it is.
enum HardwareKey {
    /// Call once, before the engine starts.
    static func install() {
        guard SecureEnclave.isAvailable else { return }
        #if DEBUG
        if ProcessInfo.processInfo.environment["REMVANTA_KEY_SELFTEST"] == "1" { selfTest() }
        #endif
        remvanta_set_key_store({ _, operation, handle, handleLength, message, messageLength, out, capacity in
            let handle = handle.map { Data(bytes: $0, count: handleLength) } ?? Data()
            let message = message.map { Data(bytes: $0, count: messageLength) } ?? Data()
            guard let result = HardwareKey.run(operation, handle: handle, message: message), result.count <= capacity, let out else { return -1 }
            result.copyBytes(to: out, count: result.count)
            return Int32(result.count)
        }, nil)
    }

    /// The four operations of `remvanta_key_fn` (remvanta_core.h).
    private static func run(_ operation: Int32, handle: Data, message: Data) -> Data? {
        do {
            switch operation {
            case 1:
                guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, .privateKeyUsage, nil) else { return nil }
                return try SecureEnclave.P256.Signing.PrivateKey(accessControl: access).dataRepresentation
            case 2:
                return try SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: handle).publicKey.x963Representation
            case 3:
                // CryptoKit hashes the message with SHA-256; the raw form is r then s, 64 bytes.
                return try SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: handle).signature(for: message).rawRepresentation
            case 4:
                // The sealed copy is the only thing there is: the core removes its file.
                return Data()
            default:
                return nil
            }
        } catch {
            return nil
        }
    }

    #if DEBUG
    /// Makes a key, signs with it and checks the signature, then ends the app. For tests.
    private static func selfTest() -> Never {
        let message = Data("remvanta key self-test".utf8)
        guard let handle = run(1, handle: Data(), message: Data()),
              let publicKey = run(2, handle: handle, message: Data()),
              let signature = run(3, handle: handle, message: message),
              let again = run(3, handle: handle, message: message),
              let key = try? P256.Signing.PublicKey(x963Representation: publicKey),
              let parsed = try? P256.Signing.ECDSASignature(rawRepresentation: signature)
        else {
            FileHandle.standardError.write(Data("key self-test: FAILED, the Secure Enclave did not make or use a key\n".utf8))
            exit(1)
        }
        let ok = key.isValidSignature(parsed, for: message) && publicKey.count == 65 && signature.count == 64 && again != signature
        let text = "key self-test: \(ok ? "ok" : "FAILED") handle \(handle.count) bytes, public key \(publicKey.count) bytes, signature \(signature.count) bytes\n"
        FileHandle.standardError.write(Data(text.utf8))
        exit(ok ? 0 : 1)
    }
    #endif
}
