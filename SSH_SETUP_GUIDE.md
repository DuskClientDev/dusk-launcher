# SSH Setup Guide for GitHub Push

## Prerequisites
- You have a GitHub account
- You're at `/home/dr_/Projects/dusk` (the Dusk launcher project)

## Step-by-Step Instructions

### 1. Generate SSH Key
```bash
ssh-keygen -t ed25519 -C "dusk@users.noreply.github.com"
# Press Enter for all defaults (file: ~/.ssh/id_ed25519)
```

### 2. Start ssh-agent
```bash
eval "$(ssh-agent -s)"
```

### 3. Add Key to Agent
```bash
ssh-add ~/.ssh/id_ed25519
```

### 3b. Copy Public Key to Clipboard
```bash
cat ~/.ssh/id_ed25519.pub
# Copy the entire output
```

### 4. Add Key to GitHub
1. Go to: https://github.com/settings/keys
2. Click **New SSH key**
3. Paste the key (from step 3b)
4. Give it a title: `Dusk Launcher`
5. Click **Add key**

### 5. Test SSH Connection
```bash
ssh -T git@github.com
```
**Expected output:**
```
Hi DuskLuncher! You've successfully authenticated, but GitHub does not provide shell access.
```

### 5b. Set Remote to SSH
```bash
git remote set-url origin git@github.com:DuskLuncher/DuskLuncher.git
git remote -v
# Should now show: git@github.com:DuskLuncher/DuskLuncher.git
```

### 6. Push master Branch (Full Project)
```bash
git push -u origin master
```
**What pushes:** 12,535 files — complete Dusk launcher project including:
- 8 themes from `dusk_themes.zip`
- Horizon→Dusk rebrand in 7 SVG files
- i18n catalogs (86 languages)
- Palette version 3 migration
- Amber accent `0xD98E4A`
- Indigo→navy night sky gradient
- Custom icons (hicolor ICO ICNS favicons)
- Source code, builds, desktop entry

### 7. Push gh-pages Branch (Website)
```bash
git push -u origin gh-pages
```
**What pushes:** `website/index.html` — Project showcase site with:
- Features grid (themes, night sky, appearance, i18n, icons, migration)
- Clean responsive HTML/CSS
- Ready for GitHub Pages publishing

### 7b. Enable GitHub Pages (after push)
1. Go to GitHub: **Settings → Pages**
2. **Source:** Deploy from a branch
3. **Branch:** `gh-pages` `/ (root)`
4. Site will be live at:
   - `https://DuskLuncher.github.io/DuskLuncher/` (user/organization Pages)
   - Or `https://USERNAME.github.io/DuskLuncher/` if using user/organization `dusk.github.io`

### Quick Reference Commands
```bash
# After generating key and adding to ssh-agent:
eval "$(ssh-agent -s)"
ssh-add ~/.ssh/id_ed25519

# Set SSH remote
git remote set-url origin git@github.com:DuskLuncher/DuskLuncher.git

# Push both branches
git push -u origin master
git push -u origin gh-pages
```

### Troubleshooting
- **Host key verification failed**: Run `ssh-keyscan -H github.com >> ~/.ssh/known_hosts`
- **Permission denied (publickey)**: Ensure `ssh-add ~/.ssh/id_ed25519` was run and key is in GitHub settings
- **fatal: Could not read from remote repository**: Ensure the key matches the GitHub account

### What You're Pushing
**master branch** (12,535 files):
- Complete Dusk launcher Rust project
- 8 themes from `dusk_themes.zip` with palettes/accents/looks
- Night sky gradient: indigo → near-black purple
- Amber default accent: `0xD98E4A`
- `Horizon` → `Dusk` rebrand in all SVGs
- i18n: English source catalog + 86-language catalogs
- `palette_version=3` migration clearing stale accents
- Custom icons: hicolor (16–512), ICO, ICNS, favicons
- `dusk.desktop` with `Icon=dusk`, clean no-Horizon leftovers
- Release binary at `/home/dr_/Desktop/dusk`

**gh-pages branch**:
- `website/index.html` — Project showcase with features grid
- Describes themes, night sky, appearance, i18n, custom icons, migration

**Repository URL**: `https://github.com/DuskLuncher/DuskLuncher.git`

After pushing, enable GitHub Pages in repo Settings → Pages, and your site will be live!