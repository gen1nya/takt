# Takt Music Player for the Microsoft Store

The [Store workflow](../../.github/workflows/store.yml) packages a released portable x64 build for Partner Center. It runs manually or on changes to the packaging files on main. It has read access to GitHub contents and no Microsoft credentials.

1. Publish and test the portable release. Update `RELEASE` and `ZIP_SHA256` in the workflow together. Use the digest of `takt-windows-x64.zip` from that release's `SHA256SUMS`.
2. Increase `Identity/@Version` in [AppxManifest.xml](AppxManifest.xml) for each Store update. Store numbering starts at `1.0.0.0` for Takt v0.1.0. Keep the final component zero. Keep the identity, publisher and application ID stable.
3. Check that the file types still match the Windows list in `src/queue.rs`. The app requests `runFullTrust` for the native Win32 desktop process. It runs as the signed-in user and does not request elevation.
4. Download the single `.msix` artifact from the successful workflow. Use it in the **Packages** section of the Takt Music Player draft. The Store signs the package after certification. The workflow never submits or publishes it.

For a local build, run `python3 packaging/windows/prepare.py path/to/takt-windows-x64.zip SHA256 stage` with Python 3 and `rsvg-convert` on PATH. Use a fresh staging directory. Copy that directory to a Windows build environment with a recent Windows SDK and PowerShell 7.4 or newer. Run `./packaging/windows/pack.ps1 -Stage stage -Output dist` there. MakePri indexes the icons and MakeAppx packages the files. The script unpacks the result and compares the payload hashes. Test installation, startup, playback and file associations on Windows before submitting for certification.
