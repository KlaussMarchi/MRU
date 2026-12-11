#ifndef FAST_ACCEL_STEPPER_SHIM_H
#define FAST_ACCEL_STEPPER_SHIM_H
#include <Arduino.h>


// O MOTOR DE PASSO COMO O FastAccelStepper O MOVE: TRAPÉZIO DE VELOCIDADE, FREIANDO QUANDO A DISTÂNCIA ATÉ O ALVO CHEGA A v²/2a; travel É O QUE O EIXO ANDOU DE VERDADE
class FastAccelStepper{
  public:
	std::mutex lock;
	double position = 0;
	double velocity = 0;
	double travel   = 0;
	double slip     = 1;    // FRAÇÃO DOS PASSOS QUE VIRA MOVIMENTO: ABAIXO DE 1, O MOTOR PERDE PASSO
	long target     = 0;
	bool forward    = false;
	uint32_t speed  = 1000;
	uint32_t accel  = 1000;

	void setDirectionPin(int, bool = true){}
	void setAutoEnable(bool){}
	void setSpeedInHz(uint32_t value){ std::lock_guard<std::mutex> guard(lock); speed = value; }
	void setAcceleration(uint32_t value){ std::lock_guard<std::mutex> guard(lock); accel = value; }
	long getCurrentPosition(){ std::lock_guard<std::mutex> guard(lock); return lround(position); }
	int8_t moveTo(long value){ std::lock_guard<std::mutex> guard(lock); forward = false; target = value; return 0; }
	int8_t runForward(){ std::lock_guard<std::mutex> guard(lock); forward = true; return 0; }

	void setCurrentPosition(long value){
		std::lock_guard<std::mutex> guard(lock);
		target  += value - lround(position);
		position = value;
	}

	int8_t move(long steps){
		std::lock_guard<std::mutex> guard(lock);
		target  = (running() ? target : lround(position)) + steps;
		forward = false;
		return 0;
	}

	void forceStopAndNewPosition(long value){
		std::lock_guard<std::mutex> guard(lock);
		velocity = 0;
		forward  = false;
		position = value;
		target   = value;
	}

	bool isRunning(){
		std::lock_guard<std::mutex> guard(lock);
		return running();
	}

	bool running() const {
		return forward || velocity != 0 || lround(position) != target;
	}

	void update(double dt){
		std::lock_guard<std::mutex> guard(lock);
		const double error = target - position;

		if(!forward && fabs(error) < 0.5 && fabs(velocity) <= accel*dt){
			travel  += slip*error;
			position = target;
			velocity = 0;
			return;
		}

		const double change = accel*dt;
		const bool braking  = !forward && velocity*error > 0 && fabs(error) <= velocity*velocity/(2.0*accel);
		const double wanted = forward ? speed : braking ? 0.0 : (error > 0 ? 1.0 : -1.0)*speed;
		velocity += constrain(wanted - velocity, -change, change);
		position += velocity*dt;
		travel   += slip*velocity*dt;
	}
};


class FastAccelStepperEngine{
  public:
	void init(){}
	FastAccelStepper* stepperConnectToPin(int pin);
};

#endif
