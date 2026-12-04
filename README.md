# OmaTerm

OmaTerm é um port independente para Linux do **Metalterm**, criado por **Alex Shumihin (pioner92)** e distribuído sob a licença MIT. O núcleo VT, os algoritmos de animação e os shaders de referência vêm desse projeto. [Metalterm original](https://github.com/pioner92/metalterm) · [Créditos e licenças](THIRD_PARTY_NOTICES.md)

Terminal para Omarchy com janela Wayland sem barra de título nem botões. O shell roda em um PTY local. O renderizador Vulkan usa o modelo de terminal, os eventos de exclusão e os algoritmos de movimento do [Metalterm 0.2.1](https://github.com/pioner92/metalterm/tree/6a4306a33ab287d359da516ded21c34d30b21791).

## Abrir

Procure **OmaTerm** no lançador ou execute `omaterm`. Para abrir um programa diretamente, use, por exemplo, `omaterm -e nvim`. A roda navega pelo histórico. Arraste o mouse para selecionar texto. Use Ctrl+Shift+C para copiar e Ctrl+Shift+V para colar.

Segure **Ctrl** e pressione **+** ou **=** para aumentar a fonte, **−** (tecla de menos) para diminuir e **0** para restaurar o tamanho configurado. Os atalhos também funcionam no teclado numérico. O zoom vale para a janela atual.

Ao digitar no prompt, cada letra faz a entrada **Rise**. Backspace aciona **Shatter** na posição do caractere apagado. A rolagem usa **Smooth**, e o cursor usa **Ease**. Como no original, um programa que redesenha a tela alternativa, como o Neovim, controla sua grade sem disparar uma animação por caractere redesenhado. As janelas e os atalhos do desktop ficam a cargo do Hyprland.

## Tema e movimento

As cores de fundo, texto, cursor, seleção e a paleta ANSI vêm do tema ativo do Omarchy. O programa observa trocas de tema e atualiza a janela aberta. O arquivo gerado `ghostty.conf` fornece os valores das cores e `colors.toml` fornece o destaque. A fonte padrão vem de `fc-match monospace`. O perfil opcional do foot usa a fonte e as cores configuradas nele.

As preferências de movimento usam a sintaxe do Metalterm em `~/.config/omaterm/settings.toml`. Os valores abaixo já são os padrões.

```toml
[motion]
keypress = "rise"
delete_mode = "shatter"
feed_lift = "smooth"
cursor_motion = "ease"
duration = 240
intensity = 1.0
```

Aplique uma mudança de movimento abrindo uma nova janela. O efeito de digitação `echo` desenha a cópia expansiva do caractere diretamente no prompt de um shell reconhecido por OSC 133. Essa adaptação permite o efeito na janela mínima, sem o painel de entrada do aplicativo macOS.

## Compilar

O build usa Rust, compilador C, pkg-config, SDL3, Wayland, wayland-scanner, wayland-protocols com ext-background-effect-v1 (1.46 ou superior), Pango/Cairo, FreeType, Fontconfig, fcft 3.3 ou superior e Pixman. A execução requer um driver Vulkan, sessão Wayland e tema Omarchy. Os shaders da aplicação são incluídos no binário.

```sh
cargo build --release --locked
./target/release/omaterm
```

Para instalar por usuário, no diretório do projeto:

```sh
install -Dm755 target/release/omaterm ~/.local/bin/omaterm
install -Dm644 packaging/omaterm.desktop ~/.local/share/applications/omaterm.desktop
```

## Usar as preferências do foot

Se você já usa foot, o OmaTerm pode ler a mesma configuração ao abrir. O vínculo abaixo acompanha substituições do arquivo e inclui o tema indicado pelo seu foot.ini.

```sh
mkdir -p ~/.config/omaterm
ln -s ../foot/foot.ini ~/.config/omaterm/foot.ini
```

O perfil usa a família e o tamanho da fonte em pontos, as margens em pixels lógicos, a paleta, a forma e a piscada do cursor, o histórico, o multiplicador da roda e o valor de TERM. Ele reconhece os atalhos de área de transferência e de Return modificado usados no perfil. Para fundos translúcidos, a composição Vulkan aplica o alpha e pede blur ao compositor Wayland quando disponível. As cores e a opacidade acompanham alterações do perfil aberto. Reabra a janela após mudar a tipografia. As animações continuam configuradas em `~/.config/omaterm/settings.toml`.

Para escolher o OmaTerm como terminal padrão, coloque `omaterm.desktop` na primeira linha de `~/.config/xdg-terminals.list` após a instalação. Verifique com `xdg-terminal-exec --print-id`. O lançador aceita diretório inicial, identificador da janela e título para aplicativos de terminal do Omarchy.

## Verificar

- `cargo test --locked --workspace` exercita o núcleo VT, o PTY Linux, o teclado e os estados de animação.
- `python3 verification/foot-text.py` compara a grade e os pixels de texto do foot e do OmaTerm nas escalas 1× e 1,5×. `python3 verification/foot-surface.py target/release/omaterm` compara a composição de fundos com várias opacidades, vídeo reverso e tela cheia em Sway isolado.
- `verification/check-keypress.sh` compara 5.800 amostras com o cabeçalho original de digitação, compilado na CPU. Para obter a tabela diretamente de uma GPU Apple, execute `swift verification/keypress-metal.swift upstream/shaders/keypress.h > keypress-metal.tsv` no Mac e passe esse arquivo ao script no Linux.
- Os testes de exclusão fornecem 96 quadros Vulkan e duas referências independentes, uma para a GPU Apple e outra para execução local das expressões originais. A comparação usa uma máscara de glifo compartilhada. [Captura e comparação](verification/deletion/README.md)
- `cargo test --release --locked gpu::tests::vulkan -- --ignored --nocapture --test-threads=1` testa pixels e mede quadros fora da tela, esperando a GPU concluir cada quadro.
- `omaterm --measure` abre por cerca de oito segundos um processo de teste isolado. O teste preenche a grade e mede do envio de cada entrada ao PTY até o primeiro quadro apresentado que contém a resposta do filho. O relatório mostra os percentis dessa latência e dos intervalos entre quadros, usando o relógio do compositor Wayland (`wp_presentation`). Execute no monitor em que deseja medir a fluidez.
- `python3 verification/virtual-display.py --interactive` testa o caminho completo do teclado até o shell e verifica nos pixels a troca do diretório do tema e as atualizações da paleta. Usa Sway headless, wtype e grim. Sem `--interactive`, mede a apresentação em uma saída virtual nominal de 144 Hz.

As medições no Omarchy incluem a comparação antes e depois, o custo de renderização e os testes de fidelidade. [Resultados de latência e cadência](verification/latencia.md)

O Linux rasteriza o texto com Pango e FreeType. O macOS usa Core Text. A comparação de shaders com uma máscara comum mede a animação sem misturá-la às diferenças de fonte. A equivalência visual da janela completa ainda depende de capturas de um Mac com a mesma fonte, escala, paleta e sequência de entrada.
