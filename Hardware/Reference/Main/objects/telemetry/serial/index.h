#ifndef SERIAL_H
#define SERIAL_H
#define CMD_MIN_SIZE 3


// A PORTA DA MESA: O Serial DO ESP32 PELO CONVERSOR USB DA PLACA, A MESMA DOS COMANDOS, DAS RESPOSTAS E DO STREAM
template<int CMD_MAX_SIZE> class NextSerial{
  private:
	Listener checkTimer = Listener(20);

  public:
	Text<CMD_MAX_SIZE> command;
	const int timeout = 1000;
	unsigned long lastAckTime = 0;
	bool available = false;

	void setup(){
		Serial.println("Serial: " + String(BAUD) + " bps, comandos, respostas e stream na mesma porta");
	}

	void send(const char* msg, bool breakLine = true){
		Serial.write(msg);

		if(breakLine)
			Serial.write("\r\n");
	}

	void send(const String& msg, bool breakLine = true){
		send(msg.c_str(), breakLine);
	}

	void listen(){
		if(!checkTimer.ready() || !Serial.available())
			return;

		const unsigned long startTime = Time::get();
		reset();

		while(Serial.available() && Time::get() - startTime < timeout){
			const char letter = (char) Serial.read();
			command.concat(letter);

			if(letter == '\n')    // O PROXIMO COMANDO FICA PARA A PROXIMA LEITURA: DOIS NUMA LINHA SO, UM SE PERDIA
				break;

			if(!Serial.available())
				delayMicroseconds(2000);
		}

		clean();
		available   = command.length() > 0;
		lastAckTime = available ? Time::get() : lastAckTime;
	}

	void clean(){
		command.remove('\r');
		command.remove('\n');
		command.remove('\t');

		if(command.isEmpty() || command.length() < CMD_MIN_SIZE || command.length() > CMD_MAX_SIZE)
			reset();
	}

	void reset(){
		command.reset();
		available = false;
	}
};

#endif
