#ifndef CONSTANTS_H
#define CONSTANTS_H

// CF:protocol$x! (formato de cada amostra que o streamer imprime na serial; os mesmos números do IMU)
#define JSON_PROTOCOL 0            // {"time":1.235,"pitch":-14.982,"roll":0.000}: com nomes, só para depuração
#define LIST_PROTOCOL 1            // [1.235,-14.982,0.000]: a aquisição a 200 Hz, na ordem das chaves do JSON

// "stage" DO $status! (em que ponto do programa de movimento a mesa está)
#define IDLE_STAGE   0             // parada no nível esperando o $motion_start!
#define HOMING_STAGE 1             // procurando o fim de curso de cada eixo para achar o nível
#define STILL_STAGE  2             // os 20 s parados depois do $motion_start!: o trecho static da calibração
#define PITCH_STAGE  3             // 100 s balançando só em pitch
#define ROLL_STAGE   4             // 100 s balançando só em roll
#define REST_STAGE   5             // 100 s parada no nível antes de repetir pitch e roll
#define FAULT_STAGE  6             // fim de curso acionado fora do homing ou fim de curso não achado: motores parados até o $home!


#define BAUD 460800                // a mesma da aquisição do IMU: 200 linhas JSON/s de ~50 bytes ocupam 22%
#define RATE 200                   // Hz da leitura dos encoders, a mesma do Kernel do IMU
#endif
