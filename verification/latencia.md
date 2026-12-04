# Latência e cadência no Omarchy

Medições de 4 de dezembro de 2026 na Radeon RX 6800 XT. O teste `metalterm-linux --measure` preenche a grade de texto e envia caracteres, Backspace e quebras de linha a um filho em PTY. Cada resposta inclui um marcador de sequência. A latência vai do envio ao PTY até a primeira apresentação confirmada pelo compositor cujo modelo já inclui a resposta. A medição começa depois do teclado físico e termina antes de uma medição óptica do monitor.

## Monitor físico

Hyprland em 3840×2160 a 59,997 Hz. Na versão final a janela ocupou 1815×2085 pixels, escala 1,5, com 140 colunas e 62 linhas. A referência executou o mesmo instrumento e a mesma carga antes das otimizações.

| Operação | p95 antes, duas rodadas | p95 final | Maior intervalo entre quadros antes, por rodada | Maior intervalo final |
|---|---:|---:|---:|---:|
| Digitar | 83,04 / 83,01 ms | 33,43 ms | 50,00 / 50,00 ms | 16,67 ms |
| Apagar | 82,83 / 82,93 ms | 33,57 ms | 100,01 / 33,34 ms | 16,67 ms |
| Rolar com saída do PTY | 82,89 / 82,96 ms | 33,22 ms | 50,00 / 33,34 ms | 16,67 ms |

O executável final apresentou 120, 120 e 168 quadros nas três fases, respectivamente, com resposta confirmada para as 252 entradas. Vulkan Mailbox permite substituir um quadro pendente quando chega conteúdo novo. O compositor descartou 10, 16 e 163 submissões substituídas. As apresentações visíveis mantiveram 60 fps nas três fases durante esta rodada.

## Saída virtual

`python3 verification/virtual-display.py` configura uma saída isolada de 1920×1080 a 144 Hz nominais. No teste integrado, o p95 da latência foi 6,05 ms ao digitar, 6,02 ms ao apagar e 6,06 ms ao rolar. O compositor headless confirmou entre 164,90 e 165,22 apresentações por segundo e informou zero para o período físico de atualização. A validação em um painel físico de 120 Hz ou mais continua pendente.

## Trabalho por quadro e fidelidade

- Na grade de 160×50, o p95 do tempo de CPU para atualizar uma célula passou de 402,37 µs com reconstrução completa para 3,69 µs com atualização incremental. Na navegação de duas linhas pelo histórico, passou de 340,04 µs para 5,34 µs. Reprodução com `cargo test --release model::tests::benchmark_incremental_snapshots -- --ignored --exact --nocapture`.
- No teste Vulkan de rolagem em 1920×1080, a mediana caiu de 0,321 para 0,101 ms com o cache de geometria. O p95 caiu de 0,551 para 0,449 ms. Esses tempos incluem preparação e espera pela conclusão da GPU. Reprodução com `cargo test --release gpu::tests::vulkan -- --ignored --nocapture --test-threads=1`.
- Os 40 quadros de rolagem comparados com o caminho anterior e os 96 quadros de efeitos de exclusão comparados com as capturas Vulkan anteriores produziram os mesmos pixels. A comparação com a renderização no macOS continua pendente.
- Os testes do workspace em modo de desenvolvimento e os do aplicativo em release passaram. No workspace completo em release, o teste herdado `mouse_state_perf` falhou. Em execução isolada, o teste exige 2.808 bytes para `TermState` e mediu 2.848 neste port. A etapa de otimização não alterou essa estrutura.
