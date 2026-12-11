#ifndef ENCODER_H
#define ENCODER_H
#include <Arduino.h>


// ENCODER INCREMENTAL EM QUADRATURA: CADA BORDA DE A E DE B CONTA UM QUARTO DE PULSO, E A ORDEM DAS DUAS DÁ O SENTIDO
class Encoder{
  private:
	static constexpr int8_t STEPS[16] = {0, -1, 1, 0, 1, 0, 0, -1, -1, 0, 0, 1, 0, 1, -1, 0};    // [AB ANTERIOR][AB ATUAL]: 00→10→11→01→00 SOMA, O CONTRÁRIO SUBTRAI

	uint8_t pinA, pinB;
	volatile uint8_t state = 0;

	static void change(void* self);
	void update();

  public:
	static constexpr int PULSES = 5000;                         // LINHAS POR VOLTA DO DISCO DO ENCODER
	static constexpr double DEGREES = 360.0 / (4 * PULSES);    // 0,018 GRAU POR BORDA

	volatile int32_t count = 0;
	volatile uint32_t errors = 0;    // TRANSIÇÕES IMPOSSÍVEIS: RUÍDO, CABO OU EIXO RÁPIDO DEMAIS PARA A INTERRUPÇÃO
	int sign;

	Encoder(uint8_t a, uint8_t b, int direction):
		pinA(a),
		pinB(b),
		sign(direction){}

	void setup(){
		pinMode(pinA, INPUT_PULLUP);
		pinMode(pinB, INPUT_PULLUP);
		state = read();
		attachInterruptArg(digitalPinToInterrupt(pinA), change, this, CHANGE);
		attachInterruptArg(digitalPinToInterrupt(pinB), change, this, CHANGE);
	}

	uint8_t read();

	void reset(){
		count = 0;
	}

	float get() const {
		return sign * count * DEGREES;
	}
};


// AS ROTINAS DA INTERRUPÇÃO NA IRAM E FORA DO CORPO DA CLASSE: INLINE NA IRAM O LINKER DO XTENSA RECUSA (literal placed after use)
void IRAM_ATTR Encoder::change(void* self){
	static_cast<Encoder*>(self)->update();
}

void IRAM_ATTR Encoder::update(){
	const uint8_t current = read();
	count += STEPS[(state << 2) | current];
	errors += ((state ^ current) == 0b11);    // A E B MUDARAM JUNTOS: UMA BORDA SE PERDEU NO MEIO
	state = current;
}

uint8_t IRAM_ATTR Encoder::read(){
	return (digitalRead(pinA) << 1) | digitalRead(pinB);
}

#endif
