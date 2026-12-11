#include "device/index.h"

static const char IMAGE[] = "REF_FIRMWARE=v1.0.0";    // A MARCA NO .bin: O APP DO MRU SÓ ACEITA MRU_FIRMWARE, E ESTA DIZ QUE O ARQUIVO É DA MESA
Device device{IMAGE + 13};


void setup(){
	Serial.setRxBufferSize(1024);
	Serial.setTxBufferSize(2048);    // ANTES DO begin: O STREAM NÃO ESPERA A UART, E O LAÇO DOS MOTORES NÃO TRAVA NUMA LINHA
	Serial.begin(BAUD);
	delay(500);

	Serial.println("Serial Setup Complete... Starting Program");
	device.setup();
}

void loop(){
	device.tasks.handle();
}
