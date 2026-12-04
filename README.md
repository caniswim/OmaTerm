# ![OmaTerm](docs/media/omaterm-cover.webp)

**Um terminal Wayland para Omarchy, com texto animado em Vulkan.** As letras sobem até a linha do prompt enquanto você digita. Ao apagar, o último caractere se desfaz em partículas. Quando você troca o tema do desktop, a janela aberta assume a nova paleta.

[**▶ Assistir à demo · 55 s**](docs/media/omaterm-demo.mp4)　·　[Agentes de IA](#agentes-de-ia)　·　[Instalar](#instalar)　·　[Usar meu perfil do foot](#usar-meu-perfil-do-foot)

## Agentes de IA

No prompt do **Claude Code** e do **Codex CLI**, as letras sobem enquanto você escreve e se desfazem ao apertar Backspace. A gravação mostra os dois clientes em tela cheia. Acompanhe o final da frase quando `Revise este diff` vira `Revise este teste`.

[![Claude Code e Codex CLI em tela cheia no OmaTerm. Nos dois prompts, quatro letras se desfazem quando “diff” é apagado, e “teste” aparece no lugar.](docs/media/agentes-fullscreen.webp)](docs/media/agentes-fullscreen.mp4)

[Assistir à gravação em 60 fps](docs/media/agentes-fullscreen.mp4)

| Cliente testado | Como abrir no OmaTerm | Modos verificados |
| --- | --- | --- |
| Claude Code 2.1.334 | `omaterm -e claude` | Clássico e tela cheia (`/tui fullscreen`) |
| Codex CLI 0.173.0 | `omaterm -e codex` | Tela cheia e modo inline (`codex --no-alt-screen`) |

Os efeitos acompanham a edição do seu prompt. As respostas do agente continuam aparecendo no ritmo do próprio cliente.

## Uma janela, quatro temas

Na gravação abaixo, o comando `omarchy theme set` muda o desktop inteiro. Repare na janela ao passar das nuvens de **Tokyo Night** para os tons claros de **Catppuccin Latte**. O fundo, o texto e as cores ANSI mudam juntos, com o shell na mesma sessão.

[![Trechos da gravação do OmaTerm no Hyprland, com a janela flutuante e as mudanças de tema do desktop. Clique para abrir o vídeo completo.](docs/media/desktop-preview.webp)](docs/media/omaterm-demo.mp4)

[**Abrir a gravação completa em 1080p · 60 fps**](docs/media/omaterm-demo.mp4) · [Baixar o MP4](https://raw.githubusercontent.com/caniswim/OmaTerm/main/docs/media/omaterm-demo.mp4)

<details>
<summary><strong>Galeria · ver cada tema da gravação</strong></summary>

| Tokyo Night | Gruvbox |
|:---:|:---:|
| [![OmaTerm sobre nuvens em tons de violeta e laranja no Tokyo Night](docs/media/desktop-tokyo-night.webp)](docs/media/desktop-tokyo-night.webp) | [![OmaTerm em Gruvbox sobre uma pintura de floresta](docs/media/desktop-gruvbox.webp)](docs/media/desktop-gruvbox.webp) |
| **Catppuccin Latte** | **Everforest** |
| [![Janela clara com o fundo pastel do Catppuccin Latte](docs/media/desktop-catppuccin-latte.webp)](docs/media/desktop-catppuccin-latte.webp) | [![Janela escura sobre as montanhas enevoadas do Everforest](docs/media/desktop-everforest.webp)](docs/media/desktop-everforest.webp) |

</details>

## Digitar, apagar, rolar

Veja a correção de `motion.yaml` para `motion.toml` no prompt. **Rise** dá movimento à entrada das letras, **Shatter** acompanha o Backspace e **Ease** leva o cursor de uma posição à próxima. A rolagem também é animada.

![Captura do OmaTerm no tema Gruvbox. O comando bat é digitado, a extensão é corrigida com Backspace e o arquivo TOML aparece no terminal.](docs/media/motion.gif)

Os efeitos podem ser ajustados em `~/.config/omaterm/settings.toml`. Estes são os padrões. Abra outra janela para experimentar as mudanças.

```toml
[motion]
keypress      = "rise"
delete_mode   = "shatter"
cursor_motion = "ease"
feed_lift     = "smooth"
duration      = 240
intensity     = 1.0
```

## Instalar

Você precisa de uma sessão Wayland com tema ativo do Omarchy e driver Vulkan. Para compilar, use Rust/Cargo, compilador C, pkg-config, SDL3, wayland-scanner, wayland-protocols 1.46 ou superior, Pango/Cairo, FreeType, Fontconfig, fcft 3.3 ou superior e Pixman.

```sh
git clone https://github.com/caniswim/OmaTerm.git
cd OmaTerm
cargo build --release --locked
install -Dm755 target/release/omaterm ~/.local/bin/omaterm
install -Dm644 packaging/omaterm.desktop ~/.local/share/applications/omaterm.desktop
```

Abra **OmaTerm** no lançador, execute `omaterm` ou use `omaterm -e nvim` para ir direto ao editor. Para usá-lo com **Super+Enter** no Omarchy, coloque `omaterm.desktop` na primeira linha de `~/.config/xdg-terminals.list`. Confira a escolha com `xdg-terminal-exec --print-id`.

## Usar meu perfil do foot

Se você já acertou a fonte, o tamanho e as margens no foot, o OmaTerm pode ler o mesmo arquivo. A captura mostra o Neovim no OmaTerm com o fundo a **85% de opacidade**. O texto mantém sua própria cobertura e o papel de parede aparece através da janela.

![Neovim editando as preferências de movimento em uma janela translúcida do OmaTerm, sobre uma ilustração de montanhas ao pôr do sol](docs/media/omaterm-glass.webp)

```sh
mkdir -p ~/.config/omaterm
ln -s ../foot/foot.ini ~/.config/omaterm/foot.ini
```

O perfil lê a tipografia, a paleta, o cursor, o histórico, o multiplicador da roda e `TERM`. Cores e opacidade acompanham mudanças na janela aberta. Com `blur=yes`, o OmaTerm solicita o desfoque ao compositor. Para aplicar outra fonte, abra uma nova janela.

| Ação | Atalho |
|---|---|
| Aumentar ou diminuir a fonte | **Ctrl** com **+**, **=** ou **-** |
| Restaurar o tamanho configurado | **Ctrl+0** |
| Selecionar e copiar | Arraste o mouse e pressione **Ctrl+Shift+C** |
| Colar | **Ctrl+Shift+V** |

O zoom vale para a janela atual e também funciona com as teclas equivalentes do teclado numérico.

## Desempenho medido

Em uma Radeon RX 6800 XT com Hyprland em 4K a 60 Hz, o p95 da digitação caiu de **83,04 ms para 33,43 ms** após as otimizações. A medição começa quando a entrada é enviada ao PTY e termina quando o compositor apresenta um quadro com a resposta. Na rodada final, o maior intervalo entre quadros foi **16,67 ms** nas três cargas testadas. Os testes acima de 120 fps usaram uma saída virtual. [Método e resultados por operação](verification/latencia.md)

Para medir no seu monitor, execute `omaterm --measure`. O teste abre uma janela por cerca de oito segundos e relata a latência de digitação, exclusão e rolagem.

<details>
<summary><strong>Reproduzir os testes</strong></summary>

- `cargo test --locked --workspace` exercita o núcleo VT, o PTY, o teclado e os estados de animação.
- `python3 verification/virtual-display.py --interactive` testa entrada, zoom e troca de tema em um compositor isolado.
- `python3 verification/foot-text.py` e `python3 verification/foot-surface.py target/release/omaterm` comparam grade, texto e transparência com o foot.
- `verification/check-keypress.sh` compara 5.800 amostras de digitação com as expressões originais. A suíte de exclusão cobre 96 quadros Vulkan. [Referências e comparação com Metal](verification/deletion/README.md)

</details>

## Créditos

OmaTerm é um port independente para Linux do **Metalterm**, criado por **Alex Shumihin (pioner92)**. O núcleo de terminal, os algoritmos de movimento e os shaders de referência vêm do projeto original. O port integra esse trabalho ao Wayland, ao Vulkan e aos temas do Omarchy. [Metalterm original](https://github.com/pioner92/metalterm) · [Revisão usada no port](https://github.com/pioner92/metalterm/tree/6a4306a33ab287d359da516ded21c34d30b21791) · [Licença MIT](LICENSE) · [Créditos de terceiros](THIRD_PARTY_NOTICES.md)
