#ifndef SETTINGS_H
#define SETTINGS_H


// AS CONFIGURAÇÕES DA MESA NA FLASH, COMO NO IMU: UM JSON NA Preferences, LIDO NO BOOT E GRAVADO PELO CF:/CS:
class Settings{
  public:
	Json params;

	void import(){
		params.download("preferences");

		if(params.empty())
			erase();

		Serial.println("Settings: " + params.toString());
	}

	template<typename T> T get(const char* key, T default_value = T()) const {
		if(!params.exist(key))
			return default_value;

		T value = params.template get<T>(key);

		if constexpr (std::is_same<T, String>::value) {
			String lower = value;
			lower.toLowerCase();

			if(lower.isEmpty() || lower == "null" || lower == "nan")
				return default_value;
		}

		return value;
	}

	void save(){
		params.save("preferences");
	}

	bool isEnabled(const char* key){
		String value = params.template get<String>(key);
		value.trim();

		return (value == "false") ? false :
			   (value == "true")  ? true  : (value.toInt() > 0);
	}

	void erase(){
		Serial.println("Standard Settings Imported");
		params.clear();
		reset();
		save();
	}

	void reset(){
		params.data["protocol"]   = LIST_PROTOCOL;
		params.data["frequency"]  = RATE;
		params.data["autostream"] = false;
	}
};

#endif
