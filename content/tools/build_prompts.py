#!/usr/bin/env python3
"""Free-speech prompt items (P3 integration): interview questions and describe-a-scene prompts.

Writes content/prompts/prompts.jsonl (kind `prompt`, deterministic ids from the bank namespace). Scenes are
text-only descriptions (no image yet: `image_url` stays null). Everything is AI-drafted: `meta.review_status`
is `pending` until a person approves it. Run: python3 content/tools/build_prompts.py
"""
import json
import os
import uuid

NS = uuid.uuid5(uuid.NAMESPACE_DNS, "bank.content.clearspeak.invalid")  # same namespace as build_bank.py
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "prompts", "prompts.jsonl")
L1 = ["zh", "yue", "ja", "ko", "vi", "hi"]

# (level, question, expected answer seconds)
INTERVIEW = [
    ("A2", "Tell me about your family.", 30),
    ("A2", "What do you do every morning before work or school?", 30),
    ("A2", "What is your favourite food, and why do you like it?", 30),
    ("A2", "Describe your home. What does it look like?", 40),
    ("A2", "What did you do last weekend?", 40),
    ("A2", "Who is your best friend, and what is he or she like?", 40),
    ("A2", "What is the weather like in your city today?", 30),
    ("A2", "What do you like to do in your free time?", 30),
    ("A2", "Tell me about a place you like to visit.", 40),
    ("A2", "What are you going to do tomorrow?", 30),
    ("B1", "Tell me about a project you worked on and what you learned from it.", 60),
    ("B1", "Why are you learning English, and how do you practice?", 60),
    ("B1", "Describe a time when you helped someone.", 60),
    ("B1", "What is the best trip you have ever taken?", 60),
    ("B1", "How do you usually deal with stress?", 60),
    ("B1", "Tell me about a teacher or a manager who influenced you.", 60),
    ("B1", "What are the good and bad things about living in a big city?", 60),
    ("B1", "Describe your ideal job.", 60),
    ("B1", "What is a skill you would like to learn, and why?", 60),
    ("B1", "Tell me about a meal you remember well.", 60),
    ("B1", "How has technology changed the way you study or work?", 60),
    ("B1", "Tell me about a difficult decision you made.", 60),
    ("B1", "Why should someone visit your hometown?", 60),
    ("B1", "What do you do to stay healthy?", 60),
    ("B2", "Describe a problem at work or school and how you solved it.", 75),
    ("B2", "Tell me about a time you failed at something and what you did next.", 75),
    ("B2", "Do you prefer working alone or in a team? Give reasons.", 75),
    ("B2", "What is the biggest challenge facing young people in your country?", 75),
    ("B2", "How do you think your job will change in the next ten years?", 75),
    ("B2", "Describe a change in your life that was hard at first but turned out well.", 75),
    ("B2", "Should students be allowed to use AI tools for homework? Explain your view.", 75),
    ("B2", "Tell me about a mistake you made and what you would do differently.", 75),
    ("B2", "What makes a good leader? Give an example.", 75),
    ("B2", "Explain a hobby or interest of yours to someone who knows nothing about it.", 75),
    ("B2", "How important is it to save money? Describe your own habits.", 75),
    ("B2", "Describe a book, film or show that changed how you think.", 75),
    ("B2", "Tell me about a time you had to disagree with someone politely.", 75),
    ("B2", "Where do you see yourself in five years, and what will you do to get there?", 75),
    ("B2", "What advice would you give to someone starting their first job?", 75),
    ("B2", "Describe how people in your culture celebrate an important holiday.", 75),
]

# (level, short title, scene description the learner talks about)
SCENES = [
    ("A1", "A kitchen in the morning", "A mother is cooking eggs in a small kitchen. A boy sits at the table and drinks milk. A cat is sleeping on a chair."),
    ("A1", "A park on Sunday", "Children play football on the grass. An old man reads a newspaper on a bench. A woman walks her dog near a pond."),
    ("A1", "At the bus stop", "Three people wait at a bus stop in the rain. One holds a red umbrella. A bus is coming down the street."),
    ("A1", "A classroom", "A teacher writes on the board. Ten students sit at desks. One student raises her hand. A clock shows nine o'clock."),
    ("A1", "A birthday party", "A girl blows out candles on a cake. Her friends clap and smile. There are balloons and presents on the table."),
    ("A1", "A beach in summer", "A family sits under a big umbrella. Two children build a sandcastle. The sea is blue and a boat is far away."),
    ("A2", "A busy market", "People buy fruit and vegetables at an open market. A seller weighs apples for a customer. A child holds a bag of oranges."),
    ("A2", "A train station platform", "Passengers with suitcases wait on a platform. A man looks at the departure board. A train is arriving and a guard blows a whistle."),
    ("A2", "A restaurant at lunchtime", "Waiters carry plates between crowded tables. A couple shares a pizza. A man at the counter pays the bill."),
    ("A2", "A supermarket", "Shoppers push trolleys down an aisle. A woman compares two boxes of cereal. A worker puts milk on a shelf."),
    ("A2", "A doctor's waiting room", "Patients sit on chairs and read magazines. A nurse calls a name. A child holds his mother's hand and looks worried."),
    ("A2", "A rainy street", "People hurry along a wet street with umbrellas. A cyclist rides through a puddle. Shop lights shine in the windows."),
    ("A2", "A library", "Students study at long tables. A librarian helps a boy find a book. Someone is asleep behind a pile of papers."),
    ("A2", "A family dinner", "Grandparents, parents and children sit around a large table. Dishes of rice and soup are in the middle. Everyone is talking and laughing."),
    ("A2", "A sports day", "Runners reach the finish line while parents cheer. A girl in a blue shirt wins. A teacher holds a stopwatch."),
    ("B1", "A crowded office", "Employees work at computers in an open office. One man talks on the phone and looks stressed. A manager shows a chart to two colleagues."),
    ("B1", "A street festival", "A parade with drums and colourful costumes moves through a narrow street. Crowds watch from balconies. Vendors sell snacks and flags."),
    ("B1", "An airport check-in", "A long queue waits at a check-in desk. A traveller argues about the weight of a suitcase. A family sleeps on their bags nearby."),
    ("B1", "A traffic jam", "Cars stand bumper to bumper on a highway. A driver gets out to look ahead. A police car with flashing lights is far in front."),
    ("B1", "A hospital emergency room", "Doctors and nurses rush a patient on a bed. A worried relative stands near the door. A television shows the evening news."),
    ("B1", "A construction site", "Workers in yellow helmets lift steel beams with a crane. An engineer checks a plan. Dust fills the air and a truck unloads sand."),
    ("B1", "A farmers' field at harvest", "Farmers cut wheat while a tractor pulls a cart. Dark clouds are gathering. A boy brings water to the workers."),
    ("B1", "A university lecture", "A professor points to a diagram on a screen. Some students take notes while others use their phones. A student at the back is yawning."),
    ("B1", "A night street in a big city", "Neon signs light a narrow street. Late workers walk home and a food stall sells noodles. A taxi waits at the corner."),
    ("B1", "A moving day", "Two men carry a sofa down the stairs. A woman checks boxes against a list. A dog barks at the moving truck."),
    ("B1", "A job interview", "A candidate in a suit sits across a desk from two interviewers. One of them reads a resume. The candidate looks nervous but smiles."),
    ("B2", "A flooded village", "Water covers the road and reaches the doors of houses. Rescue workers in a small boat help an elderly couple. Neighbours carry furniture upstairs."),
    ("B2", "A protest in a city square", "Hundreds of people hold signs and shout slogans. Police stand in a line along one side. A reporter speaks into a camera."),
    ("B2", "A startup demo day", "A young founder presents a product on stage. Investors take notes in the front row. In the back, a technician fixes a cable."),
    ("B2", "A farmers' market versus a mall", "On one side of the street, vendors sell local vegetables from stalls. On the other, shoppers carry branded bags out of a glass shopping centre."),
    ("B2", "A group project gone wrong", "Four students stand around a table covered in poster paper. Two argue about the design while one looks at the clock. The fourth is on a phone call."),
    ("B2", "A busy emergency call centre", "Operators wear headsets and watch large screens with maps. One operator calmly gives instructions to a caller. A supervisor walks between the desks."),
    ("B2", "A museum visit", "A guide explains a painting to a group of tourists. A boy stares at a dinosaur skeleton. A guard watches visitors near a rope barrier."),
    ("B2", "A packed commuter train", "Commuters stand shoulder to shoulder, some reading, some wearing earphones. A woman gives her seat to an older man. Outside the window the city is just waking up."),
    ("B2", "A power cut in an apartment block", "Residents with torches gather in a dark stairwell. A man tries a fuse box. Children laugh while a woman lights candles."),
    ("B2", "A village wedding", "Guests in traditional clothes dance in a courtyard. A band plays under a canopy. The bride and groom cut a cake while relatives take photos."),
    ("B2", "A recycling centre", "Workers sort plastic, glass and paper from a conveyor belt. A truck drops a new load. A sign on the wall explains the colour of each bin."),
    ("B2", "A coffee shop with remote workers", "People sit with laptops at small tables, some wearing headphones. A barista makes a drink. One customer holds a video call in a whisper."),
    ("B2", "A school science fair", "Students stand next to their experiments and explain them to judges. A volcano model is erupting. A parent films the display with a phone."),
    ("B2", "A harbour at dawn", "Fishermen unload crates of fish onto the dock. Seagulls circle overhead. A buyer with a notebook checks the catch while the sun rises."),
]

# Numbers (1-based, within INTERVIEW) of the questions that sound like a real job or school interview.
# Every other question is an everyday open question (`open_question`), so the Speak screen does not
# label "What is your favourite food?" as an "Interview question" (FIX-019).
INTERVIEW_STYLE = {11, 12, 16, 18, 19, 22, 25, 26, 27, 29, 32, 33, 37, 38, 39}


def rows():
    for i, (lvl, q, secs) in enumerate(INTERVIEW, 1):
        task = "interview_answer" if i in INTERVIEW_STYLE else "open_question"
        yield {"content_id": f"pr-int-{i:03d}", "text": q, "level": lvl,
               "meta": {"task": task, "expected_seconds": secs, "review_status": "pending"}}
    for i, (lvl, title, desc) in enumerate(SCENES, 1):
        yield {"content_id": f"pr-pic-{i:03d}", "text": f"Describe this scene: {title}.", "level": lvl,
               "meta": {"task": "picture_description", "scene": desc, "image_url": None, "image_alt": desc,
                        "expected_seconds": 60, "review_status": "pending"}}

def main():
    out = []
    for r in rows():
        r.update(kind="prompt", id=str(uuid.uuid5(NS, r["content_id"])), l1_tags=L1)
        out.append(r)
    assert len({r["content_id"] for r in out}) == len(out) and len(INTERVIEW) == 40 and len(SCENES) == 40
    with open(OUT, "w") as f:
        for r in out:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(f"{len(out)} prompts -> {os.path.normpath(OUT)}")

if __name__ == "__main__":
    main()
