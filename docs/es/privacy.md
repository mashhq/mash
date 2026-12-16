# Tu historial y tu privacidad

<span id="what-stays-on-your-machine"></span>

## Qué permanece en tu equipo

Tus agentes conservan sus archivos de historial originales. Mash lee los historiales que elijas y los sube a tu servicio con autenticación, que puedes ejecutar en el mismo equipo o en un servidor privado. PostgreSQL conserva una copia canónica, incluido el texto confidencial. La [demo pública](https://getmash.io/demo/) usa chats de ejemplo y no tiene acceso a tu historial.

De forma predeterminada, la configuración de Compose limita Mash a la interfaz de bucle local y autentica a los clientes mediante tokens de equipo. El panel local acepta solicitudes de programas del mismo equipo. Para abrirlo desde otro dispositivo, usa el [panel con inicio de sesión (en inglés)](../dashboard-access.md).

Si un agente guarda su historial en una base de datos SQLite, como hace OpenCode, pueden aparecer archivos `-wal` y `-shm` junto a esa base de datos cuando Mash la lee. SQLite los crea para cualquier programa que la lea. El contenido de la base de datos no cambia.

<span id="choose-agent-access"></span>

## Elige el acceso de los agentes

Puedes buscar en tus chats desde el panel local o la terminal sin conectar ningún agente. Elige qué historiales lee Mash independientemente de los agentes que quieras conectar.

* **Durante la configuración**, deja todos los agentes sin marcar para evitar nuevas conexiones. Las herramientas y los complementos de Mash existentes se mantienen. [Configurar sin conectar agentes](installation.md#skip-agent-connections).
* **Para eliminar una integración existente**, elimina las herramientas de Mash y desactiva o elimina el complemento de Mash. Luego reinicia el agente. Esto incluye los complementos que hayas instalado por separado. [Eliminar la conexión de un agente](agents.md#disconnect-an-agent).
* **Para dejar de indexar una fuente**, [cambia los historiales que lee Mash (en inglés)](../dashboard-settings.md#choose-which-histories-mash-reads). Las conexiones existentes se mantienen y puedes seguir buscando en los chats que Mash ya haya indexado. [Eliminar un chat de Mash](#remove-a-chat).

Cuando conectas un agente durante la configuración de Mash, Mash registra sus herramientas e intenta instalar su complemento. [Qué se instala al conectar un agente](agents.md#what-the-connection-installs).

<span id="when-history-can-leave-your-machine"></span>

## Cuándo puede salir el historial de tu equipo

| Cómo usas Mash                              | Qué se puede leer o enviar                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Búsqueda en el panel o la terminal          | Mash envía la solicitud a tu servicio y muestra el historial que recibe. Si el servicio se ejecuta en otro equipo, ese equipo recibe la consulta.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Herramientas de agentes conectados (MCP)    | Un agente puede buscar en los chats indexados y leer los mensajes que coincidan junto con la conversación que los rodea. El agente puede enviar lo que lee al proveedor de su modelo.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Complemento de Mash con los hooks activados | El complemento puede proporcionar al agente detalles de chats recientes y recuerdos guardados al iniciar una sesión, y añadir fragmentos de chats cuando el agente lee un archivo relacionado. Tanto los recuerdos sobre un repositorio como los personales proceden de todos los equipos que comparten tu servicio de Mash. Por eso, un recuerdo guardado en tu portátil puede llegar a un agente de tu equipo de escritorio. Estas pistas pueden llegar al proveedor del modelo del agente incluso sin una conexión MCP. [Qué ocurre automáticamente y cómo desactivarlo](plugin.md#what-happens-without-asking).                                                                                                                                                                                                                                                                                                     |
| Indexación y uso de varios equipos          | Mash sube a tu servidor los chats seleccionados y los archivos adjuntos que conserva. Cualquier equipo con un token del mismo grupo puede leerlos. Para evitar futuras subidas, cambia los proveedores seleccionados y detén los procesos de supervisión o de indexación de datos pendientes. El historial conservado permanece hasta que lo elimines expresamente. [Revisa qué vas a subir](shared-index.md#before-sharing).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| Mashy en el panel                           | Si activas Mashy, envía tus preguntas, los fragmentos seleccionados y el texto de los chats y los recuerdos que lee al [servicio de modelos que configures (en inglés)](../configuration.md#the-dashboard-assistant). Con Mashy activado, si abres un mes que aún no tiene una reflexión escrita en [Your month (en inglés)](../insights.md#your-month), Mashy la redacta. Para ello envía los datos medidos del mes, los títulos de los chats, las primeras instrucciones, una muestra limitada de los mensajes del mes y lo que haya leído en un máximo de diez consultas, con las credenciales ocultas. Al pulsar **Summarize** en un chat, solo se envían fragmentos de los capítulos de ese chat, con las credenciales ocultas. Se incluyen las primeras líneas del diálogo de cada capítulo y las dos últimas si es largo. Nunca se envían las llamadas a herramientas ni sus resultados. [Desactivar Mashy (en inglés)](../mashy.md#turn-mashy-off). |
| Anotación en el servicio de Mash            | Solo cuando pulsas **Annotate** y confirmas la estimación, o cuando pulsas **Summarize** en un chat mientras el servicio realiza las anotaciones, se envía el diálogo de cada capítulo hasta el límite asignado a ese capítulo, con las credenciales ocultas y sin incluir nunca las llamadas a herramientas ni sus resultados. Después se envían las notas de los capítulos. Todo se envía al servicio de modelos que se haya [configurado para el servicio de Mash (en inglés)](../insights.md#annotate-chats). Las notas se guardan en la base de datos de tu historial, se eliminan cuando olvidas el chat y nunca se exportan.                                                                                                                                                                                                                                                                                                 |
| Detección de desacuerdos en Your month      | Solo si añades [`[decisions]`](../configuration.md#friction-decisions), cuando Mashy redacta la reflexión de un mes, Mash envía al servicio de decisión que configures (TypeSafe) el inicio de cada instrucción que escribiste en un chat que iniciaste, junto con el final del mensaje anterior del agente y con las credenciales ocultas. El objetivo es determinar si expresaste desacuerdo con el agente. Cada instrucción se envía una sola vez. Si vuelves a generar la reflexión de un mes, solo se envían las instrucciones nuevas o modificadas. Elimina la tabla para desactivar esta función.                                                                                                                                                                                                                                                                                                                |

* **Un proceso remoto de generación de embeddings** recibe texto preparado para búsquedas que puede contener datos confidenciales del historial. De forma predeterminada, los embeddings de indexación se generan en el servicio y los de las consultas siempre permanecen en el equipo local. [Inferencia de embeddings (en inglés)](../configuration.md#embedding-inference).
* **Un proceso remoto de reordenación de resultados** recibe cada consulta y los fragmentos que se van a ordenar. La reordenación se realiza en el equipo local salvo que actives la opción remota. [Reordenación remota de resultados (en inglés)](../configuration.md#remote-reranking).
* **La generación de recuerdos a partir de chats anteriores** envía los chats existentes que selecciones al proveedor del agente que elijas y en el que hayas iniciado sesión. Durante la configuración, Mash te pide permiso antes de hacerlo. [Cómo se generan recuerdos a partir de chats anteriores](records.md#backfill-earlier-memory).

<span id="where-mash-stores-data"></span>

## Dónde guarda Mash los datos

PostgreSQL guarda el historial canónico y los recuerdos guardados en el equipo que aloja el servicio. Qdrant almacena los datos derivados para las búsquedas, incluidos los diálogos en los que se puede buscar. Compose conserva ambos en volúmenes de disco persistentes y usa otro volumen para la configuración del servicio y el registro de equipos. [Almacenamiento del servicio (en inglés)](../local-search.md#where-history-is-stored)

Cada cliente guarda en su directorio de Mash la configuración, las credenciales y una cola persistente de subidas pendientes. Los datos cuya recepción aún no se ha confirmado pueden contener historial y se conservan para reintentar el envío. Los puntos de control confirmados de cada fuente indican qué datos se aceptaron. [Consulta qué se elimina al desinstalar](uninstall.md)

<span id="the-insights-runtime"></span>

## El entorno de ejecución de Insights

El entorno de ejecución de Insights es el programa de Python que genera gráficos y realiza los análisis numéricos en los que se basan los temas, las agrupaciones, la cronología del proyecto y la exportación de gráficos. En todos los tipos de servicio permanece desactivado hasta que ejecutas `mash insights install`, y `mash insights uninstall` vuelve a desactivarlo. [Qué funciones necesitan el entorno de ejecución (en inglés)](../insights.md#where-insights-runs)

* **Dónde se ejecuta:** en el equipo que ejecuta el servicio de Mash, nunca en un servicio de terceros. Sin contenedores, es un programa que se ejecuta con tu cuenta de usuario, escucha en 127.0.0.1 y solo responde a solicitudes que incluyen un token que únicamente posee el servidor de Mash. Si usas contenedores, se ejecuta en un contenedor de la red interna del conjunto de servicios, sin puertos publicados ni ruta de acceso a Internet.
* **Qué lee:** solo lo que el servidor de Mash le proporciona para una solicitud concreta, como las filas de una consulta, una selección limitada de diálogos o los embeddings que envió tu equipo. No tiene credenciales de bases de datos ni lee PostgreSQL o Qdrant directamente.
* **Qué conserva:** los informes guardados y sus resultados, un conjunto por grupo, en `~/.mash/service/native/data/insights` o en el volumen `insights`, y, por cada mes abierto en Your month, la reflexión escrita y los datos medidos de ese mes, que incluyen los títulos de los chats, las primeras instrucciones y una muestra de mensajes. Los informes pueden contener fragmentos del historial. Se conservan al desinstalar el entorno de ejecución.
* **Qué envía:** nada sale del servicio. El análisis no necesita una clave de modelo ni descarga nada. Durante la instalación se descargan una sola vez Python y las bibliotecas de análisis o la imagen del contenedor del entorno de ejecución.

<span id="the-usage-log"></span>

## El registro de uso

Mash mantiene dos registros de uso y ninguno guarda el texto de los mensajes.

|                       | Registro de uso de este equipo                                                                                                                                                                     | [Registro de lecturas del historial del servicio](#the-services-log-of-history-reads)                                                                                                                           |
| --------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Qué registra          | Todos los comandos y las llamadas a herramientas de este equipo, incluidos los que fallaron antes de llegar al servicio, y el orden final de los resultados de cada búsqueda con sus puntuaciones. | Las lecturas del historial que atendió el servicio desde todos los equipos conectados y las solicitudes de análisis desglosadas por medida, relación y periodo, sin guardar nunca el texto de esas solicitudes. |
| Dónde se guarda       | `usage.sqlite3` en este equipo, del que nunca sale.                                                                                                                                                | En la base de datos del historial del servicio, junto a tu historial.                                                                                                                                           |
| Cómo se consulta      | Con cualquier herramienta de SQLite.                                                                                                                                                               | `mash query --sql`, mediante las vistas `usage` y `usage_results`.                                                                                                                                              |
| Plazo de conservación | 90 días.                                                                                                                                                                                           | 90 días.                                                                                                                                                                                                        |
| `mash forget`         | Elimina las llamadas de este equipo que hacían referencia al chat o al recuerdo.                                                                                                                   | Elimina los eventos de todos los equipos que hacían referencia al chat o al recuerdo.                                                                                                                           |

Mash registra todos los comandos y las llamadas a herramientas en `usage.sqlite3`, junto a la configuración (de forma predeterminada, en `~/.mash/usage.sqlite3`), incluidas las búsquedas, las lecturas, las consultas de recuerdos y las acciones realizadas desde la terminal, los agentes conectados y el panel. Cada fila contiene los argumentos de la llamada tal como se proporcionaron, por ejemplo, el texto de búsqueda, las rutas y los identificadores de chat, además de referencias a los resultados, pero sin el texto devuelto. También contiene el nombre de este equipo, el identificador que el agente que hizo la llamada asignó a su sesión y las mediciones de Mash al responder. Estas incluyen cómo se ejecutó la búsqueda, cuánto duró cada etapa, las puntuaciones de cada resultado y el tamaño del índice en ese momento. Las credenciales reconocibles se ocultan y nunca se guardan las cadenas ni las claves de incorporación al grupo. Solo tú puedes leer el registro, que nunca sale de este equipo. Es un archivo SQLite normal que puedes consultar directamente. [Consultar el registro de uso (en inglés)](../cli.md#usage-log)

* **Plazo de conservación:** 90 días. Mash elimina las llamadas más antiguas a medida que registra otras nuevas. Para conservarlas durante más o menos tiempo, [configura `retention_days` (en inglés)](../configuration.md#usage-log).
* **Al olvidar datos:** `mash forget CHAT_ID`, ejecutado desde la terminal o un agente, elimina del registro de este equipo todas las llamadas que hacían referencia al chat. Esto incluye las búsquedas o los listados que devolvieron el chat o alguno de sus mensajes, las llamadas cuyos argumentos incluían su identificador y todas las llamadas que Claude Code o Codex hicieron desde ese chat. Al olvidar un recuerdo, se eliminan todas las llamadas que hacían referencia a él. La fila de la propia operación de olvido registra el identificador como `[FORGOTTEN]`. Los registros de otros equipos conservan las llamadas que hacían referencia al chat hasta que caduquen o se borren en esos equipos. Lo mismo ocurre con las llamadas registradas antes de esta versión que solo devolvieron mensajes del chat y con las que hacían referencia a un recuerdo eliminado al olvidar el chat porque lo citaba.
* Detén el registro con `mash usage off` y reanúdalo con `mash usage on`. Definir `MASH_USAGE=0` en el entorno también desactiva el registro.
* Elimina todo lo registrado con `mash usage clear`. El comando pide confirmación antes de hacerlo. En un script, añade `--yes`. También borra el registro del servicio que se describe más adelante.

<span id="compare-service-candidates-with-the-final-ranking"></span>

### Compara los resultados candidatos del servicio con el orden final

Los dos registros comparten un identificador aleatorio llamado `call_id`. Identifica una llamada local sin contener texto del chat, nombres de equipos ni credenciales. Mash envía ese identificador con las solicitudes de la llamada al servicio. El registro local permanece en este equipo. Tú o un script podéis leer ambos registros y cotejar los valores no nulos de `call_id`. El servicio nunca abre tu archivo SQLite local ni realiza esa combinación de datos.

Consulta los resultados candidatos de la búsqueda del servicio a través de Mash:

```sh
mash query --sql 'SELECT u.call_id,u.node,u.id AS usage_id,r.node AS result_node,r.chat_id,r.message_id,r.rank,r.via
FROM usage u JOIN usage_results r ON (r.usage_source_id,r.usage_id)=(u.source_id,u.id)
WHERE u.operation = '\''search'\'' AND u.call_id IS NOT NULL
ORDER BY u.occurred_at DESC,r.position LIMIT 100'
```

En el equipo que hizo la llamada, consulta el orden final y las puntuaciones:

```sh
sqlite3 -header -csv ~/.mash/usage.sqlite3 'SELECT c.call_id,c.node,r.node AS result_node,r.id,r.position,r.score,r.fusion_score,r.rerank_score
FROM calls c JOIN call_results r ON r.call_id=c.id
WHERE c.call_id IS NOT NULL ORDER BY c.id DESC,r.position LIMIT 100;'
```

Aquí, `call_results.call_id` es la referencia numérica local de la fila y `calls.call_id` es el identificador de texto compartido. Para comparar las posiciones, coteja primero ese identificador de texto y luego el equipo y el identificador de chat del resultado. Una llamada local puede realizar varias lecturas en el servicio, por lo que varios eventos del servicio pueden compartir un identificador. Las filas y los clientes antiguos carecen de identificador compartido. Los fallos previos a una solicitud, la desactivación del registro, los plazos de conservación y las entradas descartadas también pueden hacer que una llamada figure en un solo registro. Cada registro limita la cantidad de resultados que conserva. Por ello, estas filas sirven para el diagnóstico, pero no constituyen un registro completo de todos los candidatos ni demuestran que un agente haya usado un resultado.

<span id="the-services-log-of-history-reads"></span>

### Registro de lecturas del historial del servicio

El servicio de Mash mantiene su propio registro de las lecturas del historial que atiende. Registra cada búsqueda, visualización, página de un chat, lista de chats o recuerdos, consulta o recuperación de recuerdos desde cualquier programa y equipo conectado, incluidas las versiones anteriores de Mash. Cada evento registra cuándo ocurrió, qué equipo hizo la solicitud, el tipo de programa (`mcp`, `cli`, `dashboard`, `raycast`, `desktop` o `hook` para los hooks del propio complemento de Mash que leen datos automáticamente para un agente), el nombre y la versión del programa cuando se proporcionan (por ejemplo, el agente que anuncia un cliente MCP), el identificador que el agente asignó al chat desde el que hizo la solicitud cuando lo proporciona (Claude Code y Codex lo hacen), los términos de búsqueda y otros parámetros, si la operación tuvo éxito, cuánto duró y hasta 50 referencias a los chats, mensajes y recuerdos mencionados en la respuesta. Cuando Mash Insights responde a una pregunta (la de un informe, una de Mashy o una enviada mediante `ask_history` por un agente), se registra la estructura del plan, nunca el texto de la pregunta. Se guardan el tipo de cada paso y la cantidad de resultados que encontró, el tiempo empleado, los tokens del modelo y su coste, y los chats citados en la respuesta. Si marcas una respuesta como incorrecta, el texto de la pregunta y su plan se conservan en el mismo registro para evaluar cómo responde Mash. Las referencias de una búsqueda son los resultados candidatos que devolvió el servicio antes de que tu equipo los ordenara. Nunca se guardan el texto de los mensajes, los vectores de búsqueda ni nada que se haya enviado a otros destinos.

* **Dónde se guarda:** en la base de datos del historial del servicio, junto a tu historial, aunque no forma parte de él. `mash export` no lo incluye, las búsquedas no lo consultan y nunca se envía fuera del servicio.
* **Quién puede leerlo:** tus equipos, mediante [consultas SQL de solo lectura (en inglés)](../insights.md) en las vistas `usage` y `usage_results`, con el mismo alcance que el historial. Cada equipo solo ve los equipos de su grupo. El mismo registro cuenta cuántas veces se lee cada recuerdo guardado. Puedes consultar esos recuentos en las vistas `memory_reads` y `memory_misses`, que no contienen términos de búsqueda, y en el campo `reads` que puede incluir una consulta de recuerdos. Los términos de búsqueda son confidenciales, al igual que tu historial. Las credenciales reconocibles se ocultan antes de guardar esos términos.
* **Plazo de conservación:** 90 días. Cada hora se eliminan los eventos más antiguos.
* **Al olvidar datos:** `mash forget CHAT_ID` elimina todos los eventos de todos los equipos del grupo que hacían referencia al chat y todos los eventos que generó el agente desde ese chat. Al olvidar un recuerdo, se eliminan todos los eventos que hacían referencia a él. Los eventos que no hacían referencia al chat conservan sus términos de búsqueda. `mash usage clear` los elimina todos.
* **Cómo desactivarlo o cambiar el plazo de conservación:** en la configuración del servicio, la sección `[usage]` admite `record = false` y `retention_days = 1` a `3650`.

<span id="try-a-small-local-setup"></span>

## Prueba una configuración local sencilla

[Prueba una búsqueda en chats de ejemplo](https://getmash.io/demo/#/search?q=invoice+exports+queue) en la demo antes de empezar. Para configurar Mash desde cero con uno de tus propios historiales:

1. Inicia el [servicio de Compose](local-search.md) en tu equipo, configura la conexión e instala el cliente. Abre `mash dash` en tu navegador.
2. Si primero aparece la pantalla de revisión, elige **Customize setup**. Deja seleccionado únicamente el historial de un agente que hayas usado en la última semana y luego elige **Next**.
3. Elige **another number of days** e introduce **7** para seleccionar el historial actualizado en los últimos siete días. Mash comprueba la actividad registrada de la conversación cuando está disponible. Si no lo está, comprueba cuándo se modificó por última vez el archivo de historial. Las conversaciones que indexa pueden contener mensajes anteriores. Elige **Next**, desactiva todas las conexiones de agentes seleccionadas y continúa hasta la pantalla de revisión.
4. Comprueba la dirección del servicio, el historial seleccionado y la opción **no agents**. Elige **Set up and index**. Cuando termine la indexación, abre **chats** y busca una palabra de esa conversación.

Más adelante puedes ampliar el intervalo o conectar un agente. [Configuración desde el panel](dashboard.md#set-up-mash-from-the-dashboard)

Si decides dejar de usar Mash, ejecuta `mash uninstall` para ver qué se eliminará. Cuando confirmes, Mash eliminará los recursos del cliente que figuren en su plan. Gestiona por separado los contenedores de Compose y el historial que conserva el servicio. [Consulta qué se elimina al desinstalar](uninstall.md)

<span id="shorten-the-history-range"></span>

## Reduce el intervalo del historial

El intervalo se aplica a las indexaciones futuras. Si lo cambias de 90 a 7 días, podrás seguir buscando en un chat que Mash ya haya indexado y que se haya actualizado por última vez hace 30 días, incluso después de volver a ejecutar la indexación. Un chat actualizado recientemente también puede contener mensajes antiguos. [Cambiar el intervalo del historial (en inglés)](../dashboard-settings.md#change-the-history-range) o [eliminar un chat de Mash](#remove-a-chat).

<span id="sensitive-information"></span>

## Información confidencial

De forma predeterminada, Mash oculta las credenciales reconocibles en los resultados y en el historial que envía. Revisa todo lo que vayas a compartir, ya que el proceso de ocultación puede pasar por alto datos secretos.

El historial canónico y las copias de seguridad portátiles aún pueden contener credenciales. Guarda las copias de seguridad en un lugar privado, igual que las conversaciones originales.

El texto delimitado por `<private>…</private>` dentro de un mismo mensaje se omite del texto que Mash guarda para ese mensaje. Ambas etiquetas deben estar presentes. Esto no elimina el texto de los archivos del propio agente ni oculta el contenido de los archivos adjuntos.

<span id="remove-a-chat"></span>

## Eliminar un chat

Busca su `chat_id` con `mash list-chats` o `mash search` y luego ejecuta:

```sh
mash forget CHAT_ID
```

Mash elimina el chat que conserva el equipo de origen y los datos que lo vinculan con los recuerdos. A continuación, actualiza los datos de búsqueda. También elimina de [Your month (en inglés)](../insights.md#your-month) las reflexiones escritas de todos los meses en los que hubo actividad en ese chat y los datos conservados de todos los meses, tanto en el servicio como en el equipo que tenga su propio entorno de ejecución de Insights. Además, elimina del [registro de lecturas del historial](#the-services-log-of-history-reads) del servicio todos los eventos que hacían referencia al chat, y del [registro de uso](#the-usage-log) de este equipo todas las llamadas que hacían referencia a él. También elimina el resumen y los nombres de los capítulos que Mashy escribió para ese chat. Un registro persistente de la eliminación impide que las indexaciones posteriores restauren el chat. Consulta el resultado del comando para comprobar si queda pendiente alguna tarea de limpieza de los datos de búsqueda.

Los archivos originales del agente, las copias de seguridad anteriores y las copias importadas de forma independiente en otros equipos siguen disponibles. Haz [una copia de seguridad](backup.md#make-a-portable-backup) antes de eliminar el chat si crees que podrías necesitarlo más adelante.

<!-- mash-docs-source: ca65663c33bfeaf48896a02381588ee44cc4df075fb763e237e6eb35f1d3f12b -->
