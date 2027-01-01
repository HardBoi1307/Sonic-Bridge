# How to Build & Run SonicBridge on macOS (Step-by-Step)

## Part 1: Get the Ready-to-Use Mac `.dmg` File Using GitHub (Free, No Mac Needed)

1. Go to **https://github.com/new** and sign in to your GitHub account.
2. Name the repository `SonicBridge` (Public or Private — both include free macOS Actions minutes) and click **Create repository**.
3. Unzip `SonicBridge-v7.1-Windows-and-macOS.zip` on your Windows PC.
4. On your new GitHub repo page, click **uploading an existing file**, drag and drop all files/folders from inside `sonicbridge/` (including the `.github` folder!), and click **Commit changes**.
   *(Tip: If uploading via Git in PowerShell instead: `git init`, `git add .`, `git commit -m "SonicBridge"`, `git remote add origin https://github.com/<your-username>/SonicBridge.git`, `git push -u origin main`.)*
5. Click the **Actions** tab at the top of your GitHub repository.
6. You will see **"Build SonicBridge for macOS"** running automatically (takes ~4–5 minutes).
7. When it turns green, click on the completed run, scroll down to **Artifacts**, and download:
   - **`SonicBridge-macOS-AppleSilicon-M1-M4`** (for M1 / M2 / M3 / M4 Macs — almost all Macs from 2020+)
   - **`SonicBridge-macOS-Intel-x64`** (for older Intel Macs)
8. Send that `.dmg` file to your friend!

---

## Part 2: How Your Friend Opens SonicBridge on Their Mac (No Jailbreak Needed)

1. Double-click the downloaded `SonicBridge-*.dmg` file.
2. Drag **SonicBridge.app** into the **Applications** folder.
3. Open **SonicBridge** from Applications.
4. Because the app is not notarized with a paid Apple Developer certificate ($99/yr), macOS will show a one-time Gatekeeper warning:
   - Open **System Settings → Privacy & Security**, scroll down, and click **Open Anyway** next to **SonicBridge**.
   - *(Alternative 1-line Terminal command if macOS says "damaged" due to quarantine flag:)*
     ```bash
     xattr -cr /Applications/SonicBridge.app
     ```
5. Double-click **SonicBridge** again—it will open with the 3-bar boot animation, PrismVeil theme, and CoreAudio device controls!
