<p align="center">
  <img src="docs/logo.png" width="128" alt="Larp Terminal">
</p>

<h1 align="center">Larp Terminal</h1>

<p align="center">
  Lekkie okno do pracy z asystentami AI na Windowsie: czat, pliki i zmiany w jednym miejscu.<br>
  Napisane w Ruście.
</p>

<p align="center">
  <a href="https://github.com/LarpClient/larp-terminal/releases/latest/download/LarpTerminal-Setup.exe"><b>⬇ Pobierz instalator</b></a>
  &nbsp;·&nbsp;
  <a href="https://larpclient.github.io/larp-terminal/">Strona</a>
</p>

## Co potrafi

- **Normalny czat zamiast terminala:** Claude Code, Codex i OpenCode odpowiadają w dymkach; widać, co czytają i zmieniają, a Claude pyta o zgodę przyciskami „Zezwól” i „Odmów”.
- **Jedno pole do pisania:** wybierasz asystenta i model z listy, piszesz i wysyłasz. Wcześniejsze rozmowy Claude Code i Codex wznawiasz jednym kliknięciem.
- **Kilku asystentów naraz:** Claude Code, Codex i OpenCode jako czaty, a Antigravity CLI, Gemini CLI i PowerShell jako terminale, obok siebie na jednym ekranie.
- **Widać, co się zmieniło:** zmienione pliki otwierają się same, z dodanymi i usuniętymi liniami. Zmiany można zatwierdzić albo cofnąć.
- **Kilka projektów:** karty jak w przeglądarce i podgląd wszystkich asystentów na jednym ekranie.
- **Zbuduj i Uruchom:** z wynikiem na żywo i przyciskiem „Napraw z AI”.
- **Zużycie i limity:** tokeny na model, projekt i narzędzie oraz limity Claude Code i Codex.
- **Edytor i pliki:** panel z prawej strony, drzewo z kolorami typów, wyszukiwanie (`Ctrl+K` pliki, `Ctrl+F` tekst), menu pod prawym przyciskiem.
- **Wygląd:** tła (gwiazdy, zorza, ocean i inne albo własne zdjęcie), animacje przycisków, kolor motywu.
- **Muzyka:** pasek „co teraz leci” z przewijaniem utworów (Larpify, Spotify, przeglądarka).

## Instalacja

1. Pobierz [`LarpTerminal-Setup.exe`](https://github.com/LarpClient/larp-terminal/releases/latest/download/LarpTerminal-Setup.exe).
2. Uruchom i kliknij **Zainstaluj**. Uprawnienia administratora nie są potrzebne.
3. Instalator nie ma podpisu cyfrowego, więc Windows SmartScreen może ostrzec przed uruchomieniem („Więcej informacji” → „Uruchom mimo to”).

Asystentów AI instaluje się osobno; Larp Terminal sam wykrywa te, które masz, i korzysta z Twoich logowań.
Odinstalujesz go w Ustawieniach Windows → Aplikacje.

## Prywatność

Larp Terminal sam niczego nie wysyła do sieci. Zużycie tokenów liczy z logów zapisanych na Twoim dysku,
a stan logowania sprawdza lokalnie. Asystenci, których w nim uruchamiasz, działają tak jak zwykle.

## Budowanie ze źródeł

Potrzebny jest [Rust](https://rustup.rs) z narzędziami MSVC.

```powershell
cargo build --release
```

Instalator pakuje zbudowaną aplikację, więc buduje się go po niej:

```powershell
cd installer; cargo build --release
```

Testy: `cargo test --release`.

## Znane ograniczenia

- Tylko Windows 10 i 11.
- Limit Claude Code pojawia się po pierwszej odpowiedzi Claude'a uruchomionego z programu (plany Pro i Max).
- Codex w czacie nie pyta o zgodę: zmienia pliki tylko w obrębie projektu. OpenCode działa według swoich ustawień zgód.
- OpenCode i Antigravity nie zapisują limitów na dysku, więc ich nie ma.
