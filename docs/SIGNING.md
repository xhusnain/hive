# Signing and notarizing the macOS builds

Hive's macOS builds are self-signed until an Apple Developer ID certificate is
added. Once the five secrets below exist in the repository
(Settings → Secrets and variables → Actions), the release workflow signs the
app with the certificate, notarizes it with Apple and staples the ticket, so
macOS opens Hive without the "Not Opened" warning. Nothing else changes.

You need a paid Apple Developer Program membership (99 USD a year).

| Secret | What it is | How to get it |
|---|---|---|
| `APPLE_TEAM_ID` | Your 10-character team ID | developer.apple.com → Account → Membership details |
| `APPLE_DEVELOPER_ID_CERT_P12_BASE64` | The "Developer ID Application" certificate with its private key, as base64 | Create it in Xcode (Settings → Accounts → Manage Certificates → + → Developer ID Application) or on developer.apple.com. In Keychain Access, right-click it → Export → `.p12` with a password. Then `base64 -i cert.p12 \| pbcopy` |
| `APPLE_DEVELOPER_ID_CERT_PASSWORD` | The password you chose when exporting the `.p12` | |
| `APPLE_NOTARIZATION_APPLE_ID` | The Apple ID email of the developer account | |
| `APPLE_NOTARIZATION_APP_PASSWORD` | An app-specific password for that Apple ID | appleid.apple.com → Sign-In and Security → App-Specific Passwords |

Add them with the GitHub CLI, for example:

```bash
gh secret set APPLE_TEAM_ID -R xhusnain/hive
gh secret set APPLE_DEVELOPER_ID_CERT_P12_BASE64 -R xhusnain/hive < <(base64 -i cert.p12)
gh secret set APPLE_DEVELOPER_ID_CERT_PASSWORD -R xhusnain/hive
gh secret set APPLE_NOTARIZATION_APPLE_ID -R xhusnain/hive
gh secret set APPLE_NOTARIZATION_APP_PASSWORD -R xhusnain/hive
```

The next release run prints "Signing with the Developer ID certificate and
notarizing." in the macOS job. Check a downloaded build with:

```bash
spctl -a -vv /Applications/Hive.app   # "accepted, source=Notarized Developer ID"
```

Windows builds are still unsigned; signing them needs a code-signing
certificate or Azure Trusted Signing and is tracked separately.
