// The sign-in sheet for T3 Code on another computer (src/sign_in_sheet.rs in the Rust crate).
//
// On a phone the approval page opens in iOS's sign-in sheet
// (ASWebAuthenticationSession) rather than in Safari, so PR Status stays on
// screen and its 127.0.0.1 listener can take the approval: in Safari, iOS
// pauses the app and the page hangs. The page ends on that listener, never
// on the sheet's callback scheme; Rust closes the sheet when the sign-in is
// over. When the user closes it, Rust is told so it can stop the sign-in.
import AuthenticationServices
import UIKit

/// Rust: the user closed the sheet (or it could not be shown).
@_silgen_name("prs_sign_in_sheet_closed")
private func signInSheetClosed()

private final class SignInSheet: NSObject, ASWebAuthenticationPresentationContextProviding {
    static let shared = SignInSheet()
    private var session: ASWebAuthenticationSession?

    /// Main thread only.
    func open(_ url: URL) {
        close()
        let session = ASWebAuthenticationSession(
            url: url,
            // Never reached: the page's redirect goes to the app's listener.
            callbackURLScheme: "org.dash.prstatus.sign-in"
        ) { _, _ in
            DispatchQueue.main.async { SignInSheet.shared.ended() }
        }
        session.presentationContextProvider = self
        // Shares Safari's cookies, so a sign-in to T3 Code there carries over.
        session.prefersEphemeralWebBrowserSession = false
        self.session = session
        if !session.start() {
            self.session = nil
            signInSheetClosed()
        }
    }

    /// Main thread only. Closing it from here is not reported back.
    func close() {
        let session = self.session
        self.session = nil
        session?.cancel()
    }

    /// The sheet went away. Reported only when it was not closed by `close`.
    private func ended() {
        guard session != nil else { return }
        session = nil
        signInSheetClosed()
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        let windows = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap { $0.windows }
        return windows.first(where: { $0.isKeyWindow }) ?? windows.first ?? ASPresentationAnchor()
    }
}

/// Rust: shows `url` in the sign-in sheet, replacing any open one.
@_cdecl("prs_sign_in_sheet_open")
public func signInSheetOpen(_ url: UnsafePointer<CChar>) {
    let text = String(cString: url)
    DispatchQueue.main.async {
        guard let link = URL(string: text) else {
            signInSheetClosed()
            return
        }
        SignInSheet.shared.open(link)
    }
}

/// Rust: closes the sheet if it is open.
@_cdecl("prs_sign_in_sheet_close")
public func signInSheetClose() {
    DispatchQueue.main.async { SignInSheet.shared.close() }
}
