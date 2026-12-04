# Verificação no Omarchy

Medição de 4 de dezembro de 2026, com o binário instalado em `~/.local/bin/metalterm-linux`. SHA-256 do executável: `b37195a9785ea43fad675d235ae4ee5a04723f1a55130ff61575e0aeb809dd9d`. GPU AMD Radeon RX 6800 XT, driver Mesa RADV NAVI21. [Base do port](https://github.com/pioner92/metalterm/tree/6a4306a33ab287d359da516ded21c34d30b21791)

## Apresentação pela janela Wayland

`metalterm-linux --measure` inicia um filho exclusivo de teste em PTY e produz três sequências de entrada. A taxa abaixo usa o intervalo entre o primeiro e o último quadro que o compositor confirmou em cada fase. Descartes são reportados separadamente.

| Saída | Operação | Quadros apresentados | Descartados | fps | p95 entre apresentações |
|---|---|---:|---:|---:|---:|
| Hyprland, Samsung 3840×2160 a 59,997 Hz | Digitar | 121 | 1 | 59,50 | 16,668 ms |
| Hyprland, mesmo monitor | Apagar | 120 | 0 | 60,00 | 16,668 ms |
| Hyprland, mesmo monitor | Rolar | 156 | 12 | 60,00 | 16,668 ms |
| Sway headless, 1920×1080 | Digitar | 325 | 0 | 164,67 | 6,144 ms |
| Sway headless, 1920×1080 | Apagar | 328 | 0 | 164,03 | 6,233 ms |
| Sway headless, 1920×1080 | Rolar | 463 | 0 | 165,26 | 6,106 ms |

A saída virtual foi configurada a 144 Hz e devolveu intervalo de atualização física igual a zero em `wp_presentation`. Os valores acima de 144 fps descrevem o relógio do compositor headless. O único monitor físico conectado oferecia 60 Hz em sua resolução nativa.

## Tempo de renderização fora da tela

Grade de 213 × 45 células em 1920 × 1080. A cada amostra, o teste prepara a cena, submete o quadro em Vulkan e espera a GPU concluir. A animação usa instantes simulados a 120 Hz. A coluna de tempo inclui o trabalho da CPU e da GPU neste teste.

| Operação | Quadros | p95 | p99 | Máximo | Acima de 8,333 ms |
|---|---:|---:|---:|---:|---:|
| Digitar | 240 | 0,531 ms | 0,727 ms | 1,068 ms | 0 |
| Apagar | 240 | 0,516 ms | 0,536 ms | 0,667 ms | 0 |
| Rolar | 240 | 0,532 ms | 0,547 ms | 0,725 ms | 0 |

## Fidelidade e uso

- Na comparação de digitação, 5.800 amostras produziram 46.400 comparações entre o port e as expressões originais compiladas na CPU. O maior erro absoluto foi `0,000001431` nos parâmetros de transformação e cor.
- Para exclusão, o teste usa o mesmo glifo, a mesma máscara, as mesmas partículas e os mesmos instantes nos dois pipelines. Todos os 12 quadros de Shatter coincidiram byte a byte na Radeon, em ambos os modos do compilador de referência. Com otimização padrão, 94 dos 96 quadros coincidiram exatamente. Os dois quadros restantes diferiram em 14 pixels no total, com desvio máximo de um nível de 8 bits por canal. [Resultados por quadro](deletion/local-comparison.tsv)
- O comparador aceita quadros extraídos diretamente de uma GPU Apple. A execução em Metal e a comparação visual de uma sessão inteira com a mesma fonte continuam pendentes. [Captura em Metal](deletion/README.md)
- No teste com uma janela Wayland isolada, teclas, Backspace e Return passaram pela SDL até o shell e resultaram na palavra esperada. O teste confirmou nos pixels a alteração do fundo, a substituição do diretório de tema e uma nova alteração depois da substituição.
