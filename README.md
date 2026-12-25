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

- **Normalny czat zamiast terminala:** Claude Code, Codex, OpenCode i Antigravity odpowiadają w dymkach; widać, co czytają i zmieniają, a Claude pyta o zgodę przyciskami „Zezwól” i „Odmów”.
- **Jedno pole do pisania:** wybierasz asystenta i model z listy, piszesz albo mówisz (rozpoznawanie mowy działa na Twoim komputerze).
- **Zespół AI:** kilka modeli dzieli się rolami i pracuje jednocześnie nad jednym projektem; lider planuje i sprawdza.
- **Widać, co się zmieniło:** zmienione pliki otwierają się same, z dodanymi i usuniętymi liniami. Zmiany można zatwierdzić albo cofnąć.
- **Kilka projektów:** karty jak w przeglądarce, rozmowy pogrupowane po projektach i zapisywane na dysku.
- **Konta i aktualizacje:** instalacja i logowanie asystentów z programu, a nowa wersja instaluje się jednym przyciskiem.
- **Zbuduj i Uruchom:** z wynikiem na żywo i przyciskiem „Napraw z AI”.
- **Zużycie i limity:** tokeny na model, projekt i narzędzie oraz limity Claude Code, Codex i Antigravity.
- **Pliki w czacie:** przeciągnij zdjęcia, pliki albo foldery na okno, albo skopiuj je w Eksploratorze i wciśnij Ctrl+V; zrzut ekranu też się wkleja. Asystent dostaje ich ścieżki.
- **Działa w tle:** krzyżyk chowa program do ikonki przy zegarku, a gdy asystent skończy albo czeka na zgodę, dostajesz powiadomienie Windows (można wyłączyć w Ustawieniach).
- **Pluginy:** strona z serwerami MCP (Figma, Context7, Notion, Playwright i inne), dodawanymi jednym kliknięciem do Claude Code, Codexa, OpenCode i Antigravity.
- **Katalogi:** rozmowy można układać we własne katalogi, a pod prawym przyciskiem zmienić nazwę, przenieść albo usunąć.
- **Układ jak w IDE:** pasek ikon, drzewo plików po lewej, kod w kartach na środku i zwykły czat po prawej (bez terminala).
- **Edytor:** szybkie kolorowanie składni, znajdź i zamień, auto-wcięcia, komentowanie, przenoszenie linii, spis funkcji, podgląd Markdowna i zdjęć, automatyczny zapis.
- **Szukanie i polecenia:** `Ctrl+P` pliki i polecenia, `Ctrl+Shift+F` tekst we wszystkich plikach.
- **Popraw to:** AI proponuje zmiany w zaznaczonym kodzie, a Ty przyjmujesz albo odrzucasz każdy kawałek (`Ctrl+I`). Podpowiedź dalszego kodu na `Ctrl+Spacja`, Tab przyjmuje.
- **Lista zadań:** wpisujesz, co zostało do zrobienia, i przydzielasz każde zadanie wybranemu AI; AI może też podsunąć pomysły.
- **Punkty cofania:** przed każdym poleceniem do AI program zapamiętuje pliki i jednym przyciskiem do nich wraca.
- **Błędy w kodzie:** JSON, Python i JavaScript sprawdzane po zapisaniu, Rust na żądanie (`cargo check`), z przyciskiem „Napraw z AI”.
- **Podgląd stron:** plik HTML na żywo obok kodu (silnik Edge z Windowsa).
- **Dwa pliki obok siebie**, minimapa i powrót otwartych kart po ponownym uruchomieniu.
- **Git:** gałąź, oznaczenia zmienionych plików w drzewie i zapisanie wersji (commit) jednym przyciskiem.
- **Zapytaj AI:** zaznaczony kod trafia do czatu (`Ctrl+L`).
- **Wygląd:** tła (także przezroczyste Lucid i Liquid Glass, gwiazdy, zorza albo własne zdjęcie), animacje przycisków, kolor motywu.
- **Muzyka:** pasek „co teraz leci” z przewijaniem utworów (Larpify, Spotify, przeglądarka).

## Instalacja

1. Pobierz [`LarpTerminal-Setup.exe`](https://github.com/LarpClient/larp-terminal/releases/latest/download/LarpTerminal-Setup.exe).
2. Uruchom i kliknij **Zainstaluj**. Uprawnienia administratora nie są potrzebne.
3. Instalator nie ma podpisu cyfrowego, więc Windows SmartScreen może ostrzec przed uruchomieniem („Więcej informacji” → „Uruchom mimo to”).

Asystentów AI instaluje się osobno; Larp Terminal sam wykrywa te, które masz, i korzysta z Twoich logowań.
Odinstalujesz go w Ustawieniach Windows → Aplikacje.

## Prywatność

Larp Terminal nie wysyła nigdzie Twoich plików, rozmów ani głosu. Sam łączy się z siecią tylko po to, żeby
sprawdzić na GitHubie, czy jest nowa wersja (można to wyłączyć w Ustawieniach), i pobrać model mowy, gdy
o to poprosisz. Zużycie tokenów liczy z logów na Twoim dysku. Asystenci, których w nim uruchamiasz, działają tak jak zwykle.

## Budowanie ze źródeł

Potrzebne są [Rust](https://rustup.rs) z narzędziami MSVC, CMake i LLVM (`libclang`, zmienna `LIBCLANG_PATH`) do rozpoznawania mowy.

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
- Codex w czacie nie pyta o zgodę: zmienia pliki tylko w obrębie projektu. Antigravity odrzuca to, na co nie ma zgody w wybranym trybie. OpenCode działa według swoich ustawień.
- Tryb „Pełny dostęp” pozwala AI bez pytania zmieniać i kasować pliki na całym komputerze.
- OpenCode nie zapisuje limitów na dysku, więc ich nie ma.
