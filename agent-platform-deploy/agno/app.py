import os
from agno.os import AgentOS
from agno.agent import Agent
from agno.models.openai import OpenAIChat
from agno.db.postgres import PostgresDb

db_url = os.getenv("AGNO_DB_URL", "postgresql+psycopg2://agno:agno@db:5432/agno")
api_key = os.getenv("OPENAI_API_KEY", "")

db = PostgresDb(id="bench-db", db_url=db_url, catch_exception=True)

agent = Agent(
    name="agent-bench",
    model=OpenAIChat(id="gpt-4o", api_key=api_key),
    db=db,
    instructions="Answer briefly. You are a benchmark agent on an isolated test bench.",
)

agent_os = AgentOS(agents=[agent])
app = agent_os.get_app()