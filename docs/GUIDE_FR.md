# Guide Utilisateur & Architecture — Tell (FR)

**Tell** est un outil open-source de dictée vocale universelle pour Windows, propulsé par [**`TelegramMessenger/TinyASR`**](https://huggingface.co/TelegramMessenger/TinyASR) (modèles Zipformer / Zapformer quantifiés en **INT4**, moteur 100 % Rust pur sans dépendance) et habillé de l'overlay matériel **TX-48 Obsidian CNC**.

---

## 1. Philosophie "Zéro Gras"

Contrairement aux outils vocaux basés sur Electron, Tauri/WebView2 ou ONNX Runtime qui immobilisent entre 250 Mo et 1,5 Go de RAM en tâche de fond :
- **Exécutable unique `tell.exe`** utilisant directement `Win32`, `DirectComposition`, `Direct2D 1.1`, `DirectWrite`, `WASAPI` et `WinHTTP`.
- **Smart Hibernation** : pendant une rafale de dictées, le modèle actif reste chaud (~100 Mo) pour une latence nulle. Après **3 minutes d'inactivité** (configurable), Tell libère les poids du modèle et purge son Working Set Windows pour retomber sous **~5 Mo de RAM** et **0,00 % CPU / GPU**.
- **Réveil sans coupure (Pre-Roll 500 ms)** : dès la milliseconde où vous appuyez sur `Ctrl + Win`, le flux micro WASAPI est capturé dans un tampon circulaire sans verrou pendant les ~20 ms de rechargement SSD du fichier `.tzf`, puis rejoué intégralement dans TinyASR — la toute première consonne n'est jamais perdue.

---

## 2. L'Overlay Micro-Instrument "TX-48 Obsidian CNC"

Inspiré de l'instrumentation matérielle de précision (`TX-6` / `OP-XY`), le boîtier `148×50 px` combine :
- **Châssis Double-Rim** : liseré extérieur noir d'encre `#050506` + ombre douce (parfaitement lisible sur Google Docs ou Word blanc) et chanfrein spéculaire intérieur `1 px` sur aluminium `#131416` (parfaitement lisible sur VS Code ou un terminal noir).
- **Puits OLED Verre Fumé `14×9` pixels entiers** :
  - **Allumage (`Boot`)** : balayage scanline blanc `1 px` de `90 ms`.
  - **Parole** : spectre 1-bit tramé avec maintien des crêtes en vermillon `#FF3B00` pendant `220 ms` suivi d'une chute par gravité.
  - **Pause respiratoire (`VAD`)** : cadre pointillé entourant `||` en ambre `#FFB800` et gel du chronomètre sur votre temps réel de parole.
  - **Re-décodage `beam=4` (`DEC`)** : balayage horizontal cyan `#00A8FF`.
  - **Injection (`INJ ↵`)** : flash émeraude `#00E070` avec coche `✓` et affichage du nombre de mots injectés (`+14W`).
  - **Annulation (`Échap`)** : croix `#FF3B00` puis fermeture cathodique CRT en une ligne centrale.
- **Télémétrie 3 lignes** :
  1. LED d'état + **`[PTT]`** (maintien Push-to-Talk) ou **`[LCK]`** inversé `#FF3B00` (mode Mains-Libres verrouillé).
  2. Chronomètre tabulaire `00:06.4` → badge émeraude **`+NW`** à l'injection.
  3. Langue + profil applicatif détecté en direct : **`FR · CODE`** (en `#00E070` dans VS Code, Cursor, RustRover, Windows Terminal, PowerShell...) ou **`FR · TXT`**.

---

## 3. Raccourcis & Manipulation

- **Maintenir `Ctrl + Win`** : mode *Push-to-Talk* (parlez tant que c'est maintenu, relâchez pour injecter). Note : sûr sur clavier français **AZERTY** (ne touche jamais à `AltGr`).
- **Double-appui rapide `Ctrl + Win`** : verrouille le mode *Mains-Libres* (`[LCK]`). Chaque phrase est injectée automatiquement lors des pauses naturelles ; un simple appui sur `Ctrl + Win` termine la session.
- **`Échap`** : annule immédiatement la dictée en cours sans rien injecter.
- **`Alt + Glisser` sur le TX-48** : déplace le module où vous voulez sur l'écran (position sauvegardée automatiquement, sans jamais faire perdre le focus clavier à votre éditeur !). Hors touche `Alt`, le boîtier est 100 % *click-through*.
- **`Alt + Clic` sur `FR · ...`** (ou `Ctrl + Win + L`) : bascule à chaud entre votre langue principale (`fr`) et secondaire (`en`).

---

## 4. Personnalisation (`config.toml` & `dictionary.toml`)

Accessible en un clic droit sur l'icône **Tell** dans la barre des tâches Windows :
- `%APPDATA%\Tell\config.toml` : raccourci clavier, langue active et secondaire (parmi les **75 langues** de TinyASR), politique mémoire (`smart`, `zero_ram`, `always_warm`), snippets vocaux (ex. `"à la ligne"` → saut de ligne), micro-clic sonore matériel optionnel (`sound_feedback = false` par défaut).
- `%APPDATA%\Tell\dictionary.toml` : vos noms propres, termes métiers, acronymes et anglicismes injectés dans le `ContextGraph` du décodeur `beam=4` de TinyASR.
