# Firmware da plataforma de referência

A plataforma de referência é a mesa de dois eixos em que o MRU é calibrado. Este firmware roda num **ESP32 DevKit**
(ESP32 clássico) e faz três coisas: **move** a mesa com dois motores de passo, **mede** o ângulo real de cada eixo com
um **encoder incremental** de 5000 pulsos por volta e **transmite** `time, pitch, roll` a 200 Hz para o MRU Monitor,
com o mesmo protocolo do firmware do MRU ([`Hardware/IMU`](../../IMU/Main/README.md)). O ponto de entrada é
[`Main.ino`](Main.ino), que identifica a versão como `v1.0.0`.

O ângulo que vai para a calibração é o do **encoder**, não o do motor: um passo perdido, uma correia frouxa ou a
folga da redução aparecem na medida, e o firmware ainda compara os dois para acusar o motor que não seguiu o comando.

## Estrutura

```text
Hardware/Reference/
├── Main/
│   ├── Main.ino                    ← versão, Serial a 460800 e device.setup()
│   ├── device/
│   │   ├── index.h                 ← Device: id, configurações, sensores, telemetria, movimento
│   │   ├── settings/index.h        ← protocol, frequency e autostream na NVS
│   │   └── tasks/index.h           ← o laço: movimento, depois telemetria
│   ├── globals/constants.h         ← códigos de protocolo e etapa, BAUD e RATE
│   ├── objects/
│   │   ├── sensors/
│   │   │   ├── index.h             ← timer de 200 Hz que lê os dois encoders e a fila das amostras
│   │   │   └── encoder/index.h     ← decodificador de quadratura ×4 por interrupção
│   │   ├── motion/
│   │   │   ├── index.h             ← homing e o programa still → pitch → roll → repouso
│   │   │   └── motor/index.h       ← um eixo: motor de passo, fins de curso e falha
│   │   └── telemetry/
│   │       ├── index.h             ← coordena comandos, respostas, eventos e stream
│   │       ├── serial/index.h      ← a porta USB da placa
│   │       ├── protocol/index.h    ← interpretação dos comandos
│   │       └── streamer/index.h    ← LIST ou JSON na frequência configurada
│   └── utils/                      ← texto, JSON, relógios (os mesmos do IMU)
└── Host/                           ← o firmware no PC, com a mesa, os encoders e os fins de curso simulados
```

A árvore é a mesma do IMU de propósito: `telemetry/protocol` dos dois firmwares tem os mesmos comandos comuns, e o
que é só da mesa (`$motion_start!`, `$home!`, `$encoder_reset!`) fica no mesmo lugar.

## Ligações

| Ligação | Pinos do ESP32 | Observação |
|---|---|---|
| Motor de pitch (eixo externo) | STEP 21 · DIR 22 | Driver de passo; 40 passos por grau na mesa |
| Motor de roll (eixo interno) | STEP 18 · DIR 19 | Idem |
| Encoder de pitch | A 27 · B 14 | Quadratura, pull-up interno, 5000 pulsos/volta |
| Encoder de roll | A 13 · B 4 | Idem |
| Fins de curso de pitch | mín 33 · máx 32 | NF para o GND com pull-up: HIGH = acionado ou fio rompido |
| Fins de curso de roll | mín 25 · máx 26 | Idem |
| Monitor | USB da placa (CP2102) | **460800 bps fixo**, 8N1 |

Pitch é o eixo **externo** do cardã e roll o **interno**, então os dois ângulos medidos são exatamente os ângulos de
Euler na ordem do ICD do Kernel (pitch primeiro, roll depois). `PITCH_SIGN` e `ROLL_SIGN` em
`objects/sensors/index.h` acertam o sentido: proa para cima é pitch positivo, boreste para baixo é roll positivo.

## O encoder incremental

Cada encoder tem dois canais, A e B, defasados de um quarto de período. Os dois geram interrupção em toda borda, e
o decodificador olha o par (estado anterior, estado atual) numa tabela de 16 entradas:

| Antes → depois | Passo |
|---|---|
| 00→10, 10→11, 11→01, 01→00 | +1 |
| 00→01, 01→11, 11→10, 10→00 | −1 |
| igual | 0 (repique da mesma borda) |
| A e B mudaram juntos | 0 e conta um **erro**: uma borda se perdeu |

São quatro contagens por pulso: 5000 × 4 = 20 000 por volta, **0,018° por contagem**. O repique de um contato volta
ao estado anterior e se cancela; a borda perdida não se recupera, e o contador `errors` do `$status!` mostra quantas
houve. As contas da interrupção ficam na IRAM.

## O que acontece ao ligar

| Ordem | Onde | O que faz |
|---|---|---|
| 1 | `Main.ino` → `setup()` | Serial a 460800, versão `REF_FIRMWARE=v1.0.0`. |
| 2 | `Device::setup()` | Id pelo MAC, configurações da NVS, telemetria. |
| 3 | `Sensors::setup()` | Liga as interrupções dos encoders e o `esp_timer` de 200 Hz. |
| 4 | `Motion::setup()` | Começa o **homing**: roll anda até o fim de curso máximo e recua 61°; depois pitch, até o máximo e recua 40°. Ali é o nível. |
| 5 | fim do homing | Zera motores e encoders no nível e envia `$HOMED!`. A mesa fica parada esperando `$motion_start!`. |

O homing não trava o laço: a serial responde e o stream segue durante ele. O `$status!` diz `"stage":"homing"`
até o fim.

## O programa de movimento

`$motion_start!` (só depois do homing) começa o programa no instante em que chega:

| Etapa | Duração | Movimento |
|---|---|---|
| `still` | 20 s | Parada no nível: o trecho `static` da calibração |
| `pitch` | 100 s | 15° a 0,3 Hz em pitch, envelope em cosseno de 2 s nas pontas |
| `roll` | 100 s | O mesmo em roll |
| `rest` | 100 s | Parada; depois volta ao pitch, em ciclo |

`$motion_stop!` leva os dois eixos de volta ao nível. Alvos fora de ±40° são cortados. Um fim de curso acionado por
mais de 50 ms fora do homing para os dois motores, envia `$FAULT:pitch!` ou `$FAULT:roll!` e recusa o
`$motion_start!` até um `$home!`.

## Protocolo

Os comandos terminam em `\n`. O que é comum aos dois firmwares funciona igual nos dois.

| Comando | Resposta | Efeito |
|---|---|---|
| `$ackoneledge!` | `$MICACK!` | O mesmo ACK do MRU. |
| `$status!` | JSON | `"device":"reference"`, id, firmware, baud, protocol, frequency, autostream, streaming, stage, elapsed, homed, working, samples, lost, uptime e os pares `angles`, `motor`, `target`, `errors` e `switches`. |
| `$settings!` | JSON | protocol, frequency, autostream. |
| `$stream_start!` / `$stream_stop!` | — | Liga ou desliga o stream; o `time` recomeça em 0 a cada início. |
| `CS:chave$valor!` | `$OK:chave=valor!` | Grava sem reiniciar. |
| `CF:chave$valor!` | — | Grava e reinicia. |
| `ID:chave$` | `$valor!` | Lê um valor gravado. |
| `MICRS` | — | Reinicia (e refaz o homing). |
| `$ERASE!` | `$ERASED!` | Volta ao padrão e reinicia. |
| `$firmware!` | `v1.0.0` | Versão. |
| `$check_sensor!` | `OK` / `NOT WORKING` | Homing concluído e, em cada eixo, encoder e motor a menos de 1° um do outro. |
| `$motion_start!` | `$OK:motion_start!` ou `$ERROR:homing!` / `$ERROR:fault!` | Começa o programa. |
| `$motion_stop!` | `$OK:motion_stop!` | Volta ao nível. |
| `$home!` | `$OK:home!` | Refaz o homing; limpa a falha. |
| `$encoder_reset!` | `$OK:encoder_reset!` ou `$ERROR:running!` | O ponto atual vira o zero dos encoders e dos motores. |

| Configuração | Valores | Padrão |
|---|---|---|
| `protocol` | 1 LIST, 0 JSON | 1 |
| `frequency` | 1 a 200 Hz (divisor inteiro de 200) | 200 |
| `autostream` | 1 transmite ao ligar, 0 espera `$stream_start!` | 0 |

**Stream.** LIST (aquisição): `[time,pitch,roll]`, como `[12.345,-7.128,0.018]`. JSON (depuração):
`{"time":12.345,"pitch":-7.128,"roll":0.018}`. O `time` é o instante, no relógio da placa, em que o timer leu os
dois encoders, em segundos desde o `$stream_start!`: não depende de quando a linha saiu pela serial. A 460800 bps a
linha LIST de 200 Hz ocupa ~12% do link.

**Eventos.** `$HOMED!` ao fim do homing e `$FAULT:eixo!` numa falha saem sozinhos, entre as linhas do stream.

## Sincronização com o MRU

O MRU e a plataforma têm cada um o seu relógio. O Monitor grava a hora de chegada de cada linha no PC (`host`) ao
lado do `time` da placa, e o `Monitor/Pipeline/Session` leva cada relógio ao do PC: em cada janela de 10 s, o menor
atraso de chegada; por esses pontos, uma reta, que acompanha a deriva do cristal de cada placa (~30 ppm, 10 ms em
5 min). Os dois ficam no mesmo relógio a menos de 0,1 ms ao longo do ensaio, e o atraso constante que sobra o Format
mede por correlação.

## Compilação e gravação

Placa **ESP32 Dev Module**, **ArduinoJson 7.4.3** e **FastAccelStepper 1.4.0**. Da raiz do repositório:

```bash
arduino-cli compile --fqbn esp32:esp32:esp32 Hardware/Reference/Main
arduino-cli upload --fqbn esp32:esp32:esp32 -p /dev/ttyUSB0 Hardware/Reference/Main
```

As constantes físicas ficam nos tipos que as usam, agrupadas no topo: passos por grau, velocidade, aceleração e
curso em `motion/motor/index.h`; recuos do homing, amplitude, frequência e tempos do programa em `motion/index.h`;
pinos, sinais e taxa dos encoders em `sensors/index.h` e `globals/constants.h`.

## Sem hardware

`Host/` compila este firmware no PC: um shim do Arduino, um `FastAccelStepper` que move cada eixo num trapézio de
velocidade, os dois encoders gerando as bordas de quadratura nas interrupções, os fins de curso no curso da mesa, a
NVS em arquivos e a porta num pty. `REF_DRIFT_PPM` põe erro no cristal; os arquivos `encoder` (`dead_pitch`,
`bounce`, `skip`), `slip` (`pitch`) e `switch` (`pitch_max`, …) na pasta de estado pedem falhas.

```bash
mkdir -p /tmp/ref-host
g++ -std=c++17 -O1 -w -DARDUINO=10000 -DARDUINOJSON_ENABLE_ARDUINO_PRINT=1 -DARDUINOJSON_ENABLE_ARDUINO_STRING=1 -DARDUINOJSON_ENABLE_PROGMEM=0 -IHardware/Reference/Host/shim -I$HOME/Arduino/libraries/ArduinoJson/src -x c++ Hardware/Reference/Host/host.cpp -o /tmp/ref-host/ref-host -lutil -lpthread
python3 Hardware/Reference/Host/scenarios.py /tmp/ref-host
```

`scenarios.py` (numpy e scipy) percorre 45 casos: boot e homing, identidade e padrões, LIST a 200 Hz com o `time`
sem buraco, resposta no meio do stream, o programa (parada no nível, senoide de 15° a 0,3 Hz medida pelo encoder,
o outro eixo parado), zero dos encoders, JSON a 50 Hz depois de `CS:` e `MICRS`, autostream, `$ERASE!`, fim de curso
fora do homing, encoder solto, motor perdendo passo, repique e borda perdida. O shim imita o hardware, não o
substitui: o tempo das interrupções, o ruído elétrico nos cabos dos encoders e a mecânica da mesa só se conferem na
placa.
