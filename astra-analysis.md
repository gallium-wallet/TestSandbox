# TestSandbox: what the three processes demonstrate

**Verdict: the isolation is meaningful.** The strongest evidence is that three programs running as the same user can exchange messages while the OS gives them different access to the same resource. The pretend wallet is an excellent test fixture for this. If the signer reads it while the app and Bluetooth cannot, the experiment demonstrates a useful property even if no real wallet is ever built.

**How to read green.** The experiment's intended meaning is “the policy was applied and holds for the tested operation.” Both required permissions and required restrictions count. A signer that can read the fixture and an app that cannot read it should both be green.

The implementation provides those two pieces of evidence separately. The UI colors each row from its own `as_planned` value (`src/ui.rs:39–42`). On Linux the policy row checks the security label and enforcement status, while the wallet row checks the read result (`src/lock/linux.rs:256–262, 388–400`). Read them together: a green wallet row alone does not identify which layer enforced the result. For comparisons across platforms, preserve both the evidence of policy application and the outcome of each operation.

**Scope.** Independent static review of the README, Rust implementation and Linux policy definitions. I did not consult the other review, run the programs, reproduce the README's VM experiments or conduct adversarial testing. Runtime observations below come from the README. This assessment concerns three communicating GUI programs; real signing and radio functionality are outside the experiment.

## What separation buys you

Consider two different questions:

1. **Can the app read the pretend wallet directly?** The operating system controls that operation. Giving the signer access does not automatically give the app access, even though they share a user account and can communicate. This is the central benefit of the design.
2. **Can the app see text entered in the signer?** Yes, by design. The helper sends typed text to the app, which stores the latest text, forwards it to the other helper and sends it to replacement helpers. The demo deliberately demonstrates communication across the boundary (`src/helper.rs:10–37`, `src/bin/app.rs:27–36, 53–83`).

Both answers can hold at once. The experiment separates **authority to perform operations**. Information deliberately sent through a pipe remains available to its recipient. Likewise, the lack of a direct signer–Bluetooth pipe describes the topology; the app provides an intentional route between them. The 4,096-byte UTF-8 framing is a transport rule (`src/wire.rs:8–29`).

This distinction also explains why the network restriction matters. The signer can participate in the demo without needing its own Internet socket. The app still receives the messages the signer chooses to send. Recording these as two separate properties makes the result much easier to interpret.

## Which controls earn their keep?

### Linux: different layers answer different questions

| Layer | What it contributes | Evidence in this repository |
|---|---|---|
| Namespaces and mounts | Give each role a different view of files, processes, networking and IPC. The wallet directory and bus sockets are selected per role. | `src/launcher/boxes.rs:124–200`; the child compares five namespace IDs with the launcher's in `src/lock/linux.rs:355–374`. |
| Landlock | Applies filesystem rules inside the process. The signer and the other roles use different read policies. | `src/lock/linux.rs:120–142, 225–247`. |
| seccomp | Restricts specific system calls, including executing another image, creating namespaces and creating network sockets according to role. | `src/lock/linux.rs:153–215`. |
| AppArmor / SELinux | Applies system-managed rules to specific programs and resources. The two policies express desktop service permissions differently. | `policy/testsandbox.apparmor:101–145, 149–172, 194–220`; `policy/testsandbox.cil:191–208, 258–290`. |
| Display system | Determines which window interactions are available independently of wallet file access. | The README's X11, Xephyr and Wayland comparisons; `src/launcher/boxes.rs:151–171`. |

The most informative result in the README is a **matched comparison on Fedora**. With boxes and Wayland held constant, the reported user-systemd and Bluetooth service results change when the policy is enabled. That gives concrete evidence that the policy contributes something observable on that system. On Ubuntu, permission to create the boxes itself depends on policy, so changing policy can change two variables at once.

Conversely, the Ubuntu and Fedora policy-only rows match the fully layered rows on the six summary columns. The table alone cannot quantify the extra benefit of namespaces. The separate namespace IDs and filesystem views provide direct evidence of the additional separation. Identical results on a small set of operations are compatible with multiple layers enforcing the same outcome.

**Wayland deserves its own column.** The README reports a major difference in window interaction under plain X11 while file and network checks can remain unchanged. The code probes X11 operations conditionally (`src/lock/linux.rs:270–279`). For Wayland results, distinguish a direct observation of the active window backend from an inference based on which display sockets were supplied and which X11 checks ran. The README identifies the matrix environment as Xvfb and Weston; preserve that context alongside desktop-session observations.

### Windows: different identities and different directions of access

The native Windows launcher creates distinct AppContainers, grants access to the programs directory, grants the signer access to the wallets directory and assigns `internetClient` to the app. It also specifies inherited handles and a child-process policy. Job membership ties process lifetime to the launcher (`src/launcher/windows.rs:170–226, 348–389`). These are concrete OS mechanisms. The job's cleanup behavior is useful independently of the access restrictions.

The two memory results in the README are compatible. They involve different callers and targets:

| Caller | Target | Operation |
|---|---|---|
| Each sandboxed program | Launcher | Request a process handle with `PROCESS_VM_READ` |
| Ordinary launcher | Signer | Request a process handle with `PROCESS_VM_READ` |

See `src/lock/windows.rs:45–70` and `src/launcher/windows.rs:290–300`. These checks measure permission to obtain a handle. Neither copies memory. Showing the arrows in the UI would explain why the first result can be blocked while the second is allowed. The first result remains valuable for the stated goal of constraining the three children.

The loopback test is also valuable: the launcher supplies a known listener and the app attempts to connect. A blocked connection is a genuine restriction and a failed functional requirement for local proxy support. Those judgments deserve separate columns. Keep Wine results separate from native AppContainer results because the `wine` build condition changes container setup and verification.

### macOS: clear role differences, narrower measurements

The programs select a Seatbelt profile and terminate if installation fails. The app and signer start from default-allow profiles with explicit restrictions; Bluetooth starts from default-deny with selected permissions. All three receive shared process-launch restrictions (`src/lock/macos.rs:15–54, 84–133`).

The signer's home-directory result illustrates the meaning of the UI particularly well. The experiment expects directory enumeration to succeed, so success counts as planned. That is an accurate statement about this profile. It says nothing about whether every role has the smallest possible set of permissions.

The four macOS probes give a useful common baseline. I would publish them alongside the equivalent Windows and Linux observations and leave unmeasured properties explicitly unknown. A smaller test suite provides less evidence for a platform ranking.

## How much weight to give each result

| Displayed claim | What the code measures | Interpretation |
|---|---|---|
| Wallet file | Each role attempts to read the designated fixture. | Strong comparison when the signer succeeds in the same run. Record whether the others saw denial or absence. |
| Internet | Linux/macOS bind a UDP socket and select a peer without sending data. Windows attempts a TCP connection to `1.1.1.1:443`. | Label the protocol and operation. UDP peer selection does not establish remote reachability. |
| Home folder | Directory enumeration, with a Linux check for a synthetic home directory in the new root. | Report the directory operation separately from access to individual files. |
| Start a program | Launch a specific executable. | A concrete direct-execution result. Keep the separate service-manager measurement. |
| Start over D-Bus | Request a nonexistent user-systemd unit; `NoSuchUnit` counts as allowed. | Report the actual response. It establishes how this request was handled; no service was observed starting. |
| Asking other services | Request introspection from the system systemd service. After bus login, the helper treats results other than permission denial as success. | Name the service and preserve timeouts and missing-service replies separately from successful replies. |
| Linux policy | Read the current label, check for the `testsandbox` prefix and check enforcement status. | Useful evidence of policy presence. Record the expected and observed role label separately. |

Sources: `src/lock/linux.rs:240–296, 376–446`, `src/lock/macos.rs:125–132`, `src/lock/windows.rs:45–75`.

### Three reporting changes with the highest payoff

1. **Preserve the reason for each outcome.** `src/lock/mod.rs:32–52` groups Linux `NotFound`, `ConnectionRefused` and `ReadOnlyFilesystem` under “not there.” A read-only filesystem can contain the requested path, and a refused connection has a different meaning from a missing path. Retain the underlying error alongside the human-readable result. Mark expected absence as a successful observation when hiding the resource is the goal.
2. **Show skipped checks.** The Linux launcher records available bus endpoints and creates a reference socket (`src/launcher/boxes.rs:424–451`). The children add tests only when the corresponding reference is available (`src/lock/linux.rs:280–295`). This is a good use of a baseline. Emit an explicit “skipped: launcher could not establish baseline” row so two runs with different coverage are easy to compare.
3. **Separate startup, configuration and test results.** Linux exits on Landlock or seccomp setup failure, while namespace setup supports a comparison fallback. The UI records deviations and signals that the window opened (`src/launcher/unix.rs:83–100`, `src/launcher/boxes.rs:312–359`, `src/lock/linux.rs:225–247`, `src/ui.rs:58–84`). Record the requested configuration, observed configuration and probe results for each process instance, including replacements. Window readiness is a lifecycle event.

## A more useful scorecard for all three platforms

Keep the existing windows and add a run summary organized around **who attempted which operation on what resource**. For example, using the README's Linux results as an illustration:

| Caller | Operation | Target | Expected | Observed | Comparison |
|---|---|---|---|---|---|
| Signer | Read | Pretend wallet | Allow | Read succeeded | Same run, same fixture |
| App | Read | Pretend wallet | Hidden | Not found | Signer read succeeded |
| Bluetooth | Read | Pretend wallet | Hidden | Not found | Signer read succeeded |

For each run, preserve OS and build versions, active policy and display backend, process generation, raw result, and whether the expectation was met. Include a separate communication result for the initial exchange and the exchange after replacement. The current automatic sequence drives UI actions on a timer (`src/bin/app.rs:113–125`); recording which messages arrived would make successful communication as visible as successful restriction.

The best headline for this experiment is a pair of results: **the intended messages arrived, and the same three processes had demonstrably different permissions.** That is meaningful OS isolation. A count of green rows or a single cross-platform rank loses the most interesting part of the evidence.
