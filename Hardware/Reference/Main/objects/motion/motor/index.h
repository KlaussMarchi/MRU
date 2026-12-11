#ifndef MOTOR_H
#define MOTOR_H
#include <FastAccelStepper.h>


// UM EIXO DA MESA: MOTOR DE PASSO COM FIM DE CURSO NOS DOIS EXTREMOS; A BUSCA DO NÍVEL ANDA SEM TRAVAR O LAÇO, ENTÃO A SERIAL RESPONDE E O STREAM SEGUE DURANTE O HOMING
class Motor{
  private:
	static constexpr float STEPS_PER_DEGREE = 40.0f;
	static constexpr float LIMIT            = 40.0f;     // graus PERMITIDOS PARA CADA LADO DO NÍVEL
	static constexpr float SEARCH           = 360.0f;    // graus ANDADOS ATRÁS DO FIM DE CURSO ANTES DE DECLARAR FALHA
	static constexpr uint32_t SPEED         = 8000;      // passos/s: 200 graus/s
	static constexpr uint32_t ACCEL         = 6000;      // passos/s²: 150 graus/s²
	static constexpr uint32_t HOME_SPEED    = 800;       // passos/s: 20 graus/s ATÉ ENCOSTAR NO FIM DE CURSO
	static constexpr uint32_t HOME_ACCEL    = 2000;
	static constexpr uint32_t DEBOUNCE      = 50;        // ms COM UM FIM DE CURSO ACIONADO ATÉ VALER COMO FALHA

	FastAccelStepperEngine* engine;
	FastAccelStepper* stepper = nullptr;
	uint8_t stepPin, dirPin, minPin, maxPin;
	float recoil;
	long origin = 0;
	long last = 0;
	uint32_t pressedTime = 0;

	long getSteps(float degrees) const {
		return lround(degrees * STEPS_PER_DEGREE);
	}

	void seek(){
		if(isPressed(maxPin)){
			stepper->forceStopAndNewPosition(stepper->getCurrentPosition());
			stepper->move(-getSteps(recoil));
			phase = RECOILING;
			return;
		}

		if(labs(stepper->getCurrentPosition() - origin) > getSteps(SEARCH))
			fail();
	}

	void settle(){
		if(stepper->isRunning())
			return;

		stepper->setCurrentPosition(0);
		stepper->setSpeedInHz(SPEED);
		stepper->setAcceleration(ACCEL);
		target      = 0.0f;
		last        = 0;
		pressedTime = 0;
		phase       = READY;
	}

	// FIM DE CURSO ACIONADO POR DEBOUNCE ms FORA DO HOMING: A MESA PASSOU DO CURSO OU O CABO DO SENSOR ROMPEU
	bool check(){
		if(!isPressed(minPin) && !isPressed(maxPin)){
			pressedTime = 0;
			return false;
		}

		if(pressedTime == 0)
			pressedTime = millis();

		if(millis() - pressedTime < DEBOUNCE)
			return false;

		fail();
		return true;
	}

  public:
	enum Phase {WAITING, SEEKING, RECOILING, READY, FAULT};

	Phase phase = WAITING;
	float target = 0.0f;

	Motor(FastAccelStepperEngine* engine, uint8_t stepPin, uint8_t dirPin, uint8_t minPin, uint8_t maxPin, float recoil):
		engine(engine),
		stepPin(stepPin),
		dirPin(dirPin),
		minPin(minPin),
		maxPin(maxPin),
		recoil(recoil){}

	void setup(){
		pinMode(minPin, INPUT_PULLUP);
		pinMode(maxPin, INPUT_PULLUP);
		stepper = engine->stepperConnectToPin(stepPin);

		if(!stepper){
			phase = FAULT;
			return;
		}

		stepper->setDirectionPin(dirPin, true);
		stepper->setAutoEnable(true);
		stepper->setSpeedInHz(SPEED);
		stepper->setAcceleration(ACCEL);
		stepper->setCurrentPosition(0);
	}

	void handle(){
		if(phase == SEEKING)
			return seek();

		if(phase == RECOILING)
			return settle();

		if(phase != READY || check())
			return;

		const long steps = getSteps(constrain(target, -LIMIT, LIMIT));

		if(steps == last)
			return;

		last = steps;
		stepper->moveTo(steps);
	}

	// ANDA ATÉ O FIM DE CURSO MÁXIMO E VOLTA recoil GRAUS: ALI É O NÍVEL, O ZERO DO MOTOR E DO ENCODER
	void home(){
		if(!stepper)
			return;

		stepper->setSpeedInHz(HOME_SPEED);
		stepper->setAcceleration(HOME_ACCEL);
		origin = stepper->getCurrentPosition();
		phase  = SEEKING;

		if(!isPressed(maxPin))
			stepper->runForward();
	}

	void stop(){
		if(stepper && stepper->isRunning())
			stepper->forceStopAndNewPosition(stepper->getCurrentPosition());
	}

	void fail(){
		stop();
		phase = FAULT;
	}

	// O PONTO ATUAL VIRA O NÍVEL: O MOTOR PASSA A CONTAR DALI, COMO O ENCODER NO $encoder_reset!
	void reset(){
		if(phase != READY)
			return;

		stepper->setCurrentPosition(0);
		target = 0.0f;
		last   = 0;
	}

	// FIM DE CURSO NORMALMENTE FECHADO PARA O GND: ACIONADO OU COM O FIO ROMPIDO, O PULL-UP LEVA A ENTRADA A HIGH
	bool isPressed(uint8_t pin) const {
		return digitalRead(pin) == HIGH;
	}

	bool getSwitch(bool upper) const {
		return isPressed(upper ? maxPin : minPin);
	}

	float get() const {
		return stepper ? stepper->getCurrentPosition() / STEPS_PER_DEGREE : 0.0f;
	}
};

#endif
