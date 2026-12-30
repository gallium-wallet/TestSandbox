# TestSandbox: Astra’s assessment of the Gemini review

**Bottom line:** The experiment demonstrates meaningful privilege separation. Gemini raises useful questions about the architecture, but its summary table gives several proposed impacts more weight than the evidence in the report supports. I would retain the README’s reported results and distinguish them from hypotheses about other operations.

## Scope and independence

I wrote `astra-analysis.md` before reading `gemini-analysis.md`. This follow-up compares Gemini’s claims with the README and source code. It is a static assessment of the evidence in the two documents. I did not rerun the experiments, independently reproduce the reported behavior, or test proposed sandbox escapes. **Unverified** means the available evidence does not settle the claim.

TestSandbox is a proof of concept for three GUI programs that exchange text while running with different permissions. The experiment uses a pretend wallet file and has no transaction signing or Bluetooth radio functionality. Those choices define the scope of this comparison.

## How to interpret the evidence

Three questions recur throughout the review:

1. **Configuration:** What does an individual policy or sandbox layer permit?
2. **Effective access:** What can the process do with all layers active in the specified environment?
3. **Observed impact:** What operation was actually performed, by which process, against which target, and with what result?

For example, a mount determines whether a path is visible. Reading a file there also depends on the filesystem permissions and active security policies. Evidence for the mount alone settles the visibility question.

The project uses **green** to mean that the intended policy was applied and holds for the tested operation. Required permissions count as much as required restrictions. The UI colors each row independently (`src/ui.rs:39–42`). On Linux, the policy row reports the label and enforcement check, while the operation rows report individual outcomes (`src/lock/linux.rs:256–269, 388–400`). Read those results together. A green wallet result and an unanswered question about desktop interaction can coexist.

## Section-by-section assessment

| Gemini section | Assessment |
|---|---|
| **1.1 Fedora session D-Bus** | The cited SELinux rules and the README document communication with desktop services. Gemini provides no runtime result establishing the further impact it describes. |
| **1.2 Ubuntu accessibility** | The README acknowledges accessibility bus communication. Gemini does not report observing its claimed desktop-wide capabilities in the tested Ubuntu configuration. |
| **1.3 Wayland** | The launcher supplies the display socket. Conclusions about available features depend on the compositor and its configuration. The report supplies no matching observations for each tested environment. |
| **1.4 Linux devices** | The cited code describes the device mount and Landlock rules. The report does not demonstrate the claimed impact under the complete top-ranked configurations. |
| **1.5 Removable drives** | The box plan concerns path visibility. The claimed file access requires evidence about effective permissions with the remaining layers active. The impact paragraph also changes the policy assumptions from those of Setup 1. |
| **2.1 Signer Landlock rules** | The role-specific treatment of reads is visible in `src/lock/linux.rs:120–142`. Conclusions about which particular files the signer can read require the other active controls and ordinary file permissions to be considered. |
| **2.2 Shared process space** | Omitting PID namespaces changes process visibility. Gemini supplies no observation establishing the additional impact described. |
| **3.1 X11 host programs** | The README explicitly documents the limitation for ordinary programs sharing the signer’s host X server. The separate Xephyr servers address a narrower question about the app and Bluetooth. |
| **3.2 Xephyr** | Xephyr adds a software dependency. Gemini identifies no specific demonstrated defect in the version or configuration tested. |
| **4.1 macOS file reads** | The quoted profile rule is present. The report supplies no runtime evidence for its additional metadata and directory-enumeration claims. The README reports the app’s home-directory check as blocked. |
| **4.2 macOS path handling** | Gemini presents a conditional hypothesis about OS path resolution. It supplies no observed result for the tested Mac. |
| **4.3 macOS temporary files** | The profile contains the quoted write allowance. That rule alone cannot establish write access to every other component’s temporary files. |
| **4.4 macOS services** | The app profile uses a default-allow policy with explicit restrictions. The specific service interactions and effects described in the report remain unverified. |
| **5.1 Windows GUI** | Gemini supplies no observed interaction between the three AppContainer windows. The README marks the relevant window-interaction questions as untested. |
| **5.2 Windows memory** | The README reports that the launcher obtained a handle with a specific read permission. Gemini’s heading claims full memory access, which exceeds the measurement. See below. |
| **5.3 Windows ACL lifecycle** | This concerns the state of the installation directory after shutdown. The report gives no before-and-after ACL observation. Track cleanup separately from access while the programs are running. |
| **6.1 Helper restart behavior** | Restart limits concern availability and supervision. The report supplies no evidence of a persistent effect across fresh launcher sessions. Record the lifetime of any observed interruption. |
| **6.2 Transaction verification** | Outside the experiment’s scope. TestSandbox deliberately exchanges UTF-8 text and implements no transactions or approval workflow. |

## Three distinctions that change the interpretation

### Windows memory access has a direction and a specific permission

The two Windows measurements involve different callers and targets:

| Caller | Target | Requested permission | README result |
|---|---|---|---|
| Each sandboxed child | Launcher | `PROCESS_VM_READ` | Blocked |
| Ordinary launcher | Signer | `PROCESS_VM_READ` | Allowed |

The children request a handle in `src/lock/windows.rs:51–60`. The launcher requests a handle and closes it in `src/launcher/windows.rs:290–300`. Neither check copies memory or requests write permission. The launcher’s result supports the README’s statement about that caller opening the signer for reading. It does not establish full access for every ordinary process. Both reported results can be correct simultaneously.

### Several limitations were already documented

The README explicitly acknowledges Fedora desktop-service communication, Ubuntu accessibility bus communication, ordinary host applications sharing the signer’s X11 display, and the Windows launcher’s memory-access result. It also notes the shared Linux kernel and lower confidence in the macOS and Windows rankings. Gemini adds discussion of possible consequences. Keep the original observations separate from those additional claims.

### A dependency belongs in the architecture assessment

Xephyr is a useful example. It adds software to maintain and trust. Its intended contribution is to place the app and Bluetooth on separate X servers. The README reports a difference between plain X11 and separate-server configurations. Document both the dependency and the measured benefit; neither observation by itself establishes a defect in Xephyr.

## Does the isolation amount to security theatre?

**No.** The clearest result is the combination of successful communication and different access to the same fixture. The signer can read the pretend wallet while the app and Bluetooth cannot, even though the three run under the same user account and deliberately exchange messages. This demonstrates a useful distinction between permission to open a file and permission to receive text through a pipe.

The README’s Fedora comparison is particularly informative. With boxes and Wayland held constant, enabling the policy changes the reported user-systemd and Bluetooth service results. That gives evidence of the policy’s contribution in that environment. Where two configurations yield identical results, the experiment provides less information about the incremental benefit of the extra layer.

On Windows, separate AppContainer identities, directory permissions and per-role network capabilities express different authority for each child. On macOS, the roles install different Seatbelt profiles and exit if installation fails. All three platforms merit continued development. The differing test coverage makes a precise cross-platform security ranking harder to justify than the individual results.

## Suggested labels for future reviews

| Label | Meaning |
|---|---|
| **Confirmed in a run** | The operation and result were observed in a specified configuration. Identify who ran it. |
| **Source-confirmed** | The code or policy directly establishes the stated configuration or behavior. |
| **Documented limitation** | The project already describes the limitation. |
| **Conditional** | The conclusion depends on additional environmental assumptions. |
| **Unverified** | The available evidence does not establish the proposed result. |
| **Out of scope** | The claim concerns functionality deliberately absent from the experiment. |

Apply labels to individual claims. A quoted policy rule can be source-confirmed while its proposed impact remains unverified. That distinction preserves the useful parts of both reviews and makes clear what the experiment has established.
