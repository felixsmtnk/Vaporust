<p align="center"><img src="assets/logo.png" width="110" alt="Vaporust"></p>

<h1 align="center">Vaporust</h1>

<p align="center">
  Un cliente de Steam ligero para PC modestos con Windows, escrito en Rust. Sin navegador integrado.<br>
  Biblioteca, tienda, comunidad, amigos y chat en una ventana. Los juegos los sigue iniciando el Steam de verdad.
</p>

<p align="center">
  <a href="../../releases/tag/v0.13.1-alpha"><b>Descargar para Windows</b></a> ·
  <a href="#funciones">Funciones</a> ·
  <a href="#contraseña-y-seguridad">Seguridad</a> ·
  <a href="#preguntas">Preguntas</a> ·
  <a href="CHANGELOG.md">Novedades</a> ·
  <a href="ROADMAP.md">Planes</a> ·
  <a href="README.md">English</a> ·
  <a href="README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg" alt="GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2B-0078d6.svg" alt="Windows 10+">
  <img src="https://img.shields.io/badge/built%20with-Rust-orange.svg" alt="Rust">
  <img src="https://img.shields.io/badge/status-alpha-red.svg" alt="alpha">
</p>

<p align="center"><img src="assets/screenshots/en/library.jpg" width="860" alt="Biblioteca"></p>

<table>
  <tr>
    <td width="50%"><img src="assets/screenshots/en/game.jpg" alt="Página del juego"></td>
    <td width="50%"><img src="assets/screenshots/en/store.jpg" alt="Tienda"></td>
  </tr>
  <tr>
    <td align="center">Página del juego</td>
    <td align="center">Tienda</td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/en/downloads.jpg" alt="Descargas"></td>
    <td><img src="assets/screenshots/en/market.jpg" alt="Mercado de la comunidad"></td>
  </tr>
  <tr>
    <td align="center">Descargas</td>
    <td align="center">Mercado de la comunidad</td>
  </tr>
</table>

> [!WARNING]
> **Un proyecto no oficial**, sin relación con Valve ni con Steam. Vaporust modifica archivos de Steam y se comunica con
> su red sin el cliente oficial. Es una versión alfa que se ofrece "tal cual", sin ninguna garantía. Úsalo bajo tu
> propia responsabilidad: consulta el [Aviso legal](#aviso-legal).

## Por qué

El cliente oficial dibuja su interfaz en un navegador integrado. Solo ese navegador ocupa cientos de megabytes, y un
portátil viejo se arrastra antes de que empiece el juego. Vaporust dibuja él mismo las páginas de siempre e inicia
Steam sin que se note, solo mientras juegas.

|   | Steam normal | **Vaporust** |
|---|---|---|
| Interfaz | navegador integrado | propia, sin navegador |
| Memoria en reposo | cientos de MB | **unos 30 MB** en un portátil viejo con gráficos Intel ([más detalles](#preguntas)) |
| Mientras juegas | el cliente y su navegador | Steam en segundo plano, con su navegador congelado y fuera de la RAM |
| Instalar y actualizar juegos | con el cliente | **sin iniciar Steam** |
| Iniciar juegos | Steam | con un Steam oculto; los juegos sin DRM, también sin él |
| Código fuente | cerrado | abierto, GPL-3.0 |

## Funciones

**Biblioteca y juegos**
- Juegos propios, instalados y del préstamo familiar en portadas o en tabla, con estantes, colecciones, géneros y filtros.
- "JUGAR" inicia Steam oculto y lo cierra después. Los logros, el tiempo de juego y la nube funcionan como siempre.
- Propiedades como en Steam: parámetros de lanzamiento, idioma, betas, volver a una versión anterior y fijarla,
  comprobación de archivos, mover, DLC, nube, Workshop. También juegos ajenos a Steam, accesos directos y scripts.

**Descargas**
- Cola con pausa, límite de velocidad, horario, elección de región y reanudación tras perder la conexión.

**Tienda y comunidad**
- Portada, búsqueda, listas de éxitos, ofertas, lista de deseados, carrito, reseñas, mentores. Los tráileres se ven en
  la página del juego.
- Noticias con comentarios, discusiones, guías, Workshop, capturas, perfiles, grupos, insignias, Tienda de puntos y
  Familia de Steam.
- Inventario y mercado con gráficos de precios. Vender e intercambiar es experimental y viene desactivado.

**Amigos y chat**
- Estados, juegos, solicitudes y apodos. Chat con pestañas, historial, búsqueda, emoticonos, stickers animados, imágenes y
  reacciones, y chats de grupo. Notificaciones propias y ligeras.

**Para PC modestos**
- Modo ligero, sin animaciones ni portadas si quieres, y devuelve memoria a Windows en la bandeja y mientras juegas.

**A tu gusto**
- Temas de color, escala del 75 al 200%, portadas propias, Big Picture para mando y complementos en el lenguaje Rhai.
- **Español, inglés, ruso y ucraniano.** Otro idioma es un solo archivo: [`lang/template.tsv`](lang/template.tsv).

## Instalación

1. Necesitas **Windows 10 u 11** y **Steam**, donde hayas iniciado sesión al menos una vez con "Recordar contraseña".
2. Descarga `Vaporust-0.13.1-alpha-windows-x64.zip` de la [página del lanzamiento](../../releases/tag/v0.13.1-alpha)
   (`windows-x86` para Windows de 32 bits).
3. Descomprímelo en cualquier carpeta y ejecuta `vaporust.exe`.
4. Inicia sesión con un código QR de la aplicación de Steam o con contraseña. O pulsa "Sin iniciar sesión": verás los
   juegos instalados, que se inician con Steam como siempre.

Vaporust avisa él mismo de las versiones nuevas, en la parte superior de la ventana.

## Contraseña y seguridad

- **La contraseña no se guarda** y solo va a Steam. Con el código QR o sin iniciar sesión ni siquiera la escribes.
- **El inicio de sesión guardado** (una clave de sesión) se cifra antes de escribirse en el disco; la clave está en el
  Administrador de credenciales de Windows. Si Windows no puede guardarla, la sesión no se guarda.
- **Sin telemetría.** Vaporust se comunica con Steam y con GitHub (buscar actualizaciones, se puede desactivar). A otros
  sitios solo acuden las funciones que los necesitan, y tu sesión nunca se envía allí: imágenes de otros sitios en el
  chat (tras pulsar "Mostrar"), precios de IsThereAnyDeal (con tu propia clave), tipos de cambio para comprobar un
  regalo, servidores de juego y los sitios que permitas a un complemento.
- **Los archivos** los compila GitHub Actions a partir de este código, con una suma `.sha256` y un certificado de
  procedencia. Cómo comprobarlos y cómo informar de una vulnerabilidad: [SECURITY.md](SECURITY.md).
- **Para quitarlo:** en Configuración, "Acerca de", quita los cambios de Vaporust en Steam y borra la carpeta.

## Qué tan listo está

Es una versión **alfa**. Lo principal se ha comprobado a mano en dos PC con Windows 10, uno de ellos un portátil viejo, y
en cada compilación se ejecutan más de 400 pruebas automáticas ([TESTING.md](TESTING.md)).

- **Poco probado:** comprar, vender e intercambiar, volver a versiones anteriores, enviar partidas a la nube y las acciones
  públicas en la comunidad. La mayor parte está desactivada hasta que la actives en la sección experimental.
- **No hay:** betas privadas con contraseña, chat de voz, configuración de Steam Input, Remote Play ni retransmisiones.
  Eso sigue en el propio Steam; los planes están en la [hoja de ruta](ROADMAP.md).
- **¿Has encontrado un error?** Copia el diagnóstico en "Acerca de" y abre una [incidencia](../../issues). No contiene tu
  usuario ni claves.

## Preguntas

<details>
<summary><b>¿Hace falta el Steam oficial?</b></summary>

Para la mayoría de los juegos, sí. Vaporust los inicia a propósito con el Steam de verdad para que funcionen los logros, la
nube, la protección anticopia y el tiempo de juego. Los juegos sin protección se pueden iniciar directamente desde sus
propiedades, pero sin logros ni nube.
</details>

<details>
<summary><b>¿Cuánta memoria usa en realidad?</b></summary>

Según la columna "Memoria" del Administrador de tareas:

- ThinkPad E330 con gráficos Intel: unos 30 MB con la ventana abierta y unos 5 MB en la bandeja.
- Un PC nuevo con una NVIDIA RTX 50: 110-150 MB, de los que unos 90 MB los ocupa el controlador gráfico incluso con una
  ventana vacía.

Mientras juegas también funciona Steam. Vaporust suspende su navegador (steamwebhelper) y Windows lo pasa al archivo de
paginación: muestra 0 MB y vuelve cuando se cierra el juego. Los demás procesos de Steam ocupan unos 10-20 MB. Son
mediciones del autor; otros contadores dan otras cifras.
</details>

<details>
<summary><b>¿Pueden bloquear mi cuenta?</b></summary>

Cualquier programa ajeno que trabaje con Steam tiene ese riesgo, y Vaporust no es oficial. Los juegos los inicia el Steam
de verdad y Vaporust no les inyecta nada. Hay una excepción, desactivada por defecto: con el "steamclient propio"
experimental, un juego iniciado sin Steam carga nuestra biblioteca en lugar de la de Steam, nunca en juegos con
antitrampas. La decisión es tuya.
</details>

<details>
<summary><b>¿Congelar el navegador de Steam estropea algo?</b></summary>

Mientras está congelado pueden no abrirse la interfaz de Steam (Shift+Tab), la configuración del mando con Steam Input ni las
ventanas de compra dentro de los juegos. Si un juego lo necesita, desactiva la congelación de steamwebhelper en la
configuración. Los logros y la nube no dependen de ella.
</details>

<details>
<summary><b>¿En qué se diferencia del modo pequeño de Steam o de Playnite?</b></summary>

Cambian el aspecto de la lista de juegos, pero Steam sigue funcionando con su navegador. Vaporust instala y actualiza los
juegos él mismo, tiene su propia tienda, amigos y chat, e inicia Steam solo mientras juegas. Si quieres juegos de
muchas tiendas en una lista, Playnite es mejor opción.
</details>

<details>
<summary><b>¿Windows de 32 bits, Windows 7, Linux, macOS?</b></summary>

Windows 10 de 32 bits tiene su propio archivo, pero Steam dejó de admitirlo el 1 de enero de 2026, así que iniciar juegos con
Steam depende allí de un cliente antiguo. Windows 7 todavía no es compatible. Linux y macOS no están previstos; en Linux
prueba [Aurelia](https://github.com/Drackrath/Aurelia).
</details>

## Cómo funciona

- **Interfaz:** [egui](https://github.com/emilk/egui), dibujada por la tarjeta gráfica.
- **Bibliotecas propias** en [`crates/`](crates): `steam` (sesión, descargas, amigos, chat, nube, sitio web), `video` (tráileres
  con el propio Windows), `plugins` y `steamclient` (experimental).
- **Inicio de juegos:** el Steam de verdad arranca oculto. 20 segundos después de empezar el juego se suspende su
  navegador; al terminar se reanuda y Steam se cierra.
- **Actualizaciones, idioma, betas:** Vaporust descarga los archivos y anota las versiones nuevas donde Steam las espera, así
  que Steam considera el juego actualizado.
- **El código** se escribe con ayuda de IA (Claude, de Anthropic), según la idea del autor y con comprobaciones a mano y
  pruebas.

## Compilar desde el código

Necesitas [Rust](https://rustup.rs/) (`rust-toolchain.toml` elige la versión) y Microsoft C++ Build Tools.

```bash
git clone https://github.com/felixsmtnk/Vaporust.git
cd Vaporust
cargo build --release
```

El programa aparece en `target\release\vaporust.exe`. Cómo se compilan la versión de 32 bits y los archivos:
[`build.yml`](.github/workflows/build.yml).

## Agradecimientos

Vaporust es un proyecto independiente con su propio código. No existiría sin quienes abrieron el camino:

- **[Aurelia](https://github.com/Drackrath/Aurelia)**, de Drackrath: la inspiración y el punto de partida de nuestra
  biblioteca de Steam.
- **[SteamInRust](https://github.com/madonchik123/SteamInRust)**, de madonchik123 y colaboradores: muchas ideas, entre ellas
  el reproductor de tráileres, los complementos y la DLL steamclient.
- **[steam-vent](https://codeberg.org/steam-vent/steam-vent)** y [steam-cdn](https://github.com/OccamyLab/steam-cdn): el
  protocolo de Steam y la descarga de juegos; Vaporust los usa en las versiones de Aurelia.
- [SteamFlow](https://github.com/weter11/SteamFlow), [OpenSteamClient](https://github.com/OpenSteamClient/OpenSteamClient),
  [SteamKit2](https://github.com/SteamRE/SteamKit), [SteamDatabase](https://github.com/SteamDatabase/Protobufs),
  [node-steam-user](https://github.com/DoctorMcKay/node-steam-user) y
  [node-steamcommunity](https://github.com/DoctorMcKay/node-steamcommunity): el conocimiento de cómo funciona Steam.
- [Steam Shadow Launcher](https://github.com/Shightrox/steam-shadow-launcher) y
  [TcNo Account Switcher](https://github.com/TCNOco/TcNo-Acc-Switcher): el cambio de cuentas de Steam.

Los avisos de licencia del código sobre el que construimos están en [THIRD_PARTY.md](THIRD_PARTY.md); todas las bibliotecas
figuran en [`Cargo.toml`](Cargo.toml).

## Aviso legal

- Vaporust **no está afiliado con Valve Corporation ni con Steam**, y estos no lo respaldan, patrocinan ni apoyan. "Steam",
  "Valve", los logotipos y los nombres de los juegos pertenecen a sus propietarios.
- El programa **modifica archivos de Steam** y se comunica con su red sin el cliente oficial. Esto puede dañar la instalación
  de Steam o de los juegos, y Valve puede restringir una cuenta por usar programas no oficiales.
- Se ofrece **"tal cual", sin ninguna garantía**. Los autores **no se hacen responsables** de pérdidas de datos,
  instalaciones dañadas, restricciones de cuenta ni otras consecuencias.

## Licencia

[GPL-3.0-or-later](LICENSE).
